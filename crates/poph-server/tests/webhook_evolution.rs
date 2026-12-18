use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::Json;
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use poph_evolution::{ATTACHMENT_CAP, ConfigEvolution, EvolutionClient, SECRET_HEADER};
use poph_server::ServerState;
use poph_server::cipher::CipherKey;
use poph_server::evolution::{
    EvolutionChannel, EvolutionRuntime, Registration, WhatsAppResolver, channels_from_config,
    effective_instance_name, reconcile_webhooks, register_webhook,
};
use poph_store::{
    FilterConversations, IntegrationChange, NewAgent, NewDepartment, NewOrg, Page, Store,
};
use poph_types::config::{EvolutionConfig, EvolutionInstanceConfig, GlobalTokenConfig};
use poph_types::{AgentId, DepartmentId, HarnessConfig, IntegrationId, MessageId, OrgId, Secret};
use rand_core::OsRng;
use reqwest::{Client, Method};
use serde_json::{Value, json};
use tokio::sync::{Semaphore, oneshot};
use tracing_subscriber::fmt::MakeWriter;

const WEBHOOK_SECRET: &str = "segredo-webhook-teste-hr26b";
const EVOLUTION_KEY: &str = "chave-evo-teste-123";
const PHONE: &str = "5511999990000";
const ADMIN_TOKEN: &str = "pophg_mwa02-admin";
const PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

#[derive(Clone)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Capture {
    type Writer = Capture;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

static LOGS: OnceLock<Arc<Mutex<Vec<u8>>>> = OnceLock::new();

fn captured_logs() -> Arc<Mutex<Vec<u8>>> {
    LOGS.get_or_init(|| {
        let buffer = Arc::new(Mutex::new(Vec::new()));
        let _ = tracing_subscriber::fmt()
            .with_writer(Capture(Arc::clone(&buffer)))
            .with_ansi(false)
            .with_max_level(tracing::Level::DEBUG)
            .try_init();
        buffer
    })
    .clone()
}

#[derive(Clone)]
struct FakeEvolution {
    downloads: Arc<AtomicUsize>,
    retry_calls: Arc<AtomicUsize>,
}

fn evolution_media_failure(message: &str) -> (StatusCode, Json<Value>) {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({
            "status": 400,
            "error": "Bad Request",
            "response": {"message": [message]},
        })),
    )
}

async fn download_fake_media(
    State(evo): State<FakeEvolution>,
    Path(instance): Path<String>,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    evo.downloads.fetch_add(1, Ordering::SeqCst);
    if instance != "loja" {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"message": "unknown instance"})),
        );
    }
    match body["message"]["key"]["id"].as_str().unwrap_or_default() {
        "MSG-IMG-1" => (
            StatusCode::OK,
            Json(json!({"base64": PNG_B64, "mimetype": "image/png"})),
        ),
        "MSG-RETRY-1" => {
            let attempt = evo.retry_calls.fetch_add(1, Ordering::SeqCst);
            if attempt == 0 {
                evolution_media_failure("TypeError: fetch failed")
            } else {
                (
                    StatusCode::OK,
                    Json(json!({"base64": PNG_B64, "mimetype": "image/png"})),
                )
            }
        }
        "MSG-EXHAUST-1" => evolution_media_failure("TypeError: fetch failed"),
        "MSG-PERMANENT-400" => evolution_media_failure("Invalid media key"),
        _ => (
            StatusCode::NOT_FOUND,
            Json(json!({"status": 404, "error": "Not Found", "message": "Message not found"})),
        ),
    }
}

async fn start_fake_evolution() -> (String, Arc<AtomicUsize>) {
    let downloads = Arc::new(AtomicUsize::new(0));
    let router = Router::new()
        .route(
            "/chat/getBase64FromMediaMessage/{instance}",
            post(download_fake_media),
        )
        .with_state(FakeEvolution {
            downloads: Arc::clone(&downloads),
            retry_calls: Arc::new(AtomicUsize::new(0)),
        });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port of the fake Evolution");
    let address = listener
        .local_addr()
        .expect("address of the fake Evolution");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{address}"), downloads)
}

struct Scenario {
    base: String,
    client: Client,
    folder: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    agent: AgentId,
    integration: IntegrationId,
    anchor: Option<AgentId>,
    no_assistant_integration: Option<IntegrationId>,
    department: Option<DepartmentId>,
    downloads: Arc<AtomicUsize>,
    disable: Option<oneshot::Sender<()>>,
}

struct Response {
    status: StatusCode,
    body: Value,
    raw: String,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        Self::build(label, false).await
    }

    async fn new_without_assistant(label: &str) -> Self {
        Self::build(label, true).await
    }

    async fn build(label: &str, with_no_assistant: bool) -> Self {
        captured_logs();
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let folder = std::env::temp_dir().join(format!(
            "poph-webhook-evo-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("dados")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("dados");
        config.server.port = 7480;
        config.validate().expect("valid configuration");

        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let org = store
            .orgs()
            .create(NewOrg {
                name: "Loja Webhook".to_owned(),
                slug: "loja-webhook".to_owned(),
                config_json: String::new(),
            })
            .expect("creates the org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Atendente Loja".to_owned(),
                    slug: "atendente-loja".to_owned(),
                    ..Default::default()
                },
            )
            .expect("creates the agent")
            .id;
        let integration: IntegrationId = store
            .create_integration(org, agent, "whatsapp".to_owned(), "active".to_owned())
            .expect("creates the integration")
            .id
            .parse()
            .expect("integration id");
        let (anchor, no_assistant_integration, department) = if with_no_assistant {
            let department = store
                .departments()
                .create(
                    org,
                    NewDepartment {
                        name: "Support".to_owned(),
                        description: String::new(),
                    },
                )
                .expect("creates the department")
                .id;
            let channel = store
                .create_org_integration(
                    org,
                    None,
                    "whatsapp".to_owned(),
                    "active".to_owned(),
                    json!({ "department_id": department.to_string() }),
                    None,
                )
                .expect("creates the channel without an assistant");
            let integration: IntegrationId =
                channel.id.parse().expect("no assistant integration id");
            (Some(channel.agent_id), Some(integration), Some(department))
        } else {
            (None, None, None)
        };

        let (url_evo, downloads) = start_fake_evolution().await;
        let evolution_client = EvolutionClient::new(
            ConfigEvolution::new(url_evo, "loja", Secret::new(EVOLUTION_KEY.to_owned()))
                .expect("fake Evolution configuration")
                .with_retry_delay(Duration::ZERO),
        )
        .expect("fake Evolution client");

        let mut channels = vec![
            EvolutionChannel {
                org,
                instance: "loja".to_owned(),
                integration,
                secret: Some(Secret::new(WEBHOOK_SECRET.to_owned())),
                client: Some(evolution_client),
                attachment_limit: ATTACHMENT_CAP,
            },
            EvolutionChannel {
                org,
                instance: "orfa".to_owned(),
                integration: IntegrationId::generate(),
                secret: Some(Secret::new(WEBHOOK_SECRET.to_owned())),
                client: None,
                attachment_limit: ATTACHMENT_CAP,
            },
            EvolutionChannel {
                org,
                instance: "without-secret".to_owned(),
                integration,
                secret: None,
                client: None,
                attachment_limit: ATTACHMENT_CAP,
            },
        ];
        if let Some(integration) = no_assistant_integration {
            channels.push(EvolutionChannel {
                org,
                instance: "without-assistant".to_owned(),
                integration,
                secret: Some(Secret::new(WEBHOOK_SECRET.to_owned())),
                client: None,
                attachment_limit: ATTACHMENT_CAP,
            });
        }
        let state = ServerState::new(Arc::clone(&store), config)
            .expect("server state")
            .with_evolution_channels(channels);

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
            store,
            org,
            agent,
            integration,
            anchor,
            no_assistant_integration,
            department,
            downloads,
            disable: Some(disable),
        };
        scenario.wait_until_up().await;
        scenario
    }

    async fn wait_until_up(&self) {
        for _ in 0..500 {
            if let Ok(r) = self
                .client
                .get(format!("{}/healthz", self.base))
                .send()
                .await
                && r.status().is_success()
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("server did not start");
    }

    async fn webhook(
        &self,
        instance: &str,
        org: &str,
        secret: Option<&str>,
        body: Value,
    ) -> Response {
        let mut http_request = self
            .client
            .post(format!("{}/webhook/evolution/{org}/{instance}", self.base));
        if let Some(secret) = secret {
            http_request = http_request.header("X-Evolution-Webhook-Secret", secret);
        }
        let response = http_request
            .json(&body)
            .send()
            .await
            .expect("resposta do webhook");
        let status = response.status();
        let raw = response.text().await.expect("response body");
        let body = serde_json::from_str(&raw).unwrap_or(Value::Null);
        Response { status, body, raw }
    }

    async fn deliver(&self, body: Value) -> Response {
        self.webhook("loja", &self.org.to_string(), Some(WEBHOOK_SECRET), body)
            .await
    }

    fn pending_count(&self) -> u64 {
        self.store
            .inbox()
            .count_pending(self.org)
            .expect("contagem da inbox")
    }

    fn conversations(&self) -> Vec<poph_store::Conversation> {
        self.store
            .conversations()
            .list(
                self.org,
                None,
                Page {
                    after: None,
                    limit: 50,
                },
            )
            .expect("lists conversations")
    }

    fn enable_matrix(&self) {
        self.store
            .matrix()
            .enable(self.org)
            .expect("enables the Matrix module of the org");
    }

    fn count(&self, sql: &str) -> i64 {
        rusqlite::Connection::open(self.store.harness_path())
            .expect("opens the database to check")
            .query_row(sql, [], |line| line.get(0))
            .expect("conta")
    }

    fn one_row(&self, sql: &str, parametro: &str) -> Vec<Option<String>> {
        rusqlite::Connection::open(self.store.harness_path())
            .expect("opens the database to check")
            .query_row(sql, [parametro], |line| {
                let mut values = Vec::new();
                for i in 0..line.as_ref().column_count() {
                    values.push(match line.get_ref(i)? {
                        rusqlite::types::ValueRef::Null => None,
                        rusqlite::types::ValueRef::Integer(n) => Some(n.to_string()),
                        rusqlite::types::ValueRef::Real(n) => Some(n.to_string()),
                        rusqlite::types::ValueRef::Text(t) => {
                            Some(String::from_utf8_lossy(t).into_owned())
                        }
                        rusqlite::types::ValueRef::Blob(_) => Some("<blob>".to_owned()),
                    });
                }
                Ok(values)
            })
            .expect("reads the line")
    }

    fn message_id(response: &Response) -> MessageId {
        response.body["message_id"]
            .as_str()
            .expect("mensagem_id na resposta")
            .parse()
            .expect("id de mensagem")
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

fn text_event(id: &str, text: &str) -> Value {
    json!({
        "event": "messages.upsert",
        "instance": "loja",
        "apikey": EVOLUTION_KEY,
        "destination": "http://harness.test/webhook/evolution/x/store",
        "data": {
            "key": {"id": id, "remoteJid": format!("{PHONE}@s.whatsapp.net"), "fromMe": false},
            "pushName": "Test Customer",
            "messageType": "conversation",
            "message": {"conversation": text},
            "messageTimestamp": 1795177000
        }
    })
}

fn image_event(id: &str, caption: &str) -> Value {
    json!({
        "event": "messages.upsert",
        "instance": "loja",
        "apikey": EVOLUTION_KEY,
        "destination": "http://harness.test/webhook/evolution/x/store",
        "data": {
            "key": {"id": id, "remoteJid": format!("{PHONE}@s.whatsapp.net"), "fromMe": false},
            "pushName": "Test Customer",
            "messageType": "imageMessage",
            "message": {"imageMessage": {
                "mimetype": "image/png",
                "caption": caption,
                "url": "https://mmg.whatsapp.net/v/t62.7118-24/fake",
                "directPath": "/v/t62.7118-24/fake",
                "mediaKey": "fake-media-key",
                "jpegThumbnail": "ZmFrZS10aHVtYg=="
            }},
            "messageTimestamp": 1795177000
        }
    })
}

fn document_event(id: &str, mimetype: &str, name: &str, caption: &str) -> Value {
    json!({
        "event": "messages.upsert",
        "instance": "loja",
        "apikey": EVOLUTION_KEY,
        "destination": "http://harness.test/webhook/evolution/x/store",
        "data": {
            "key": {"id": id, "remoteJid": format!("{PHONE}@s.whatsapp.net"), "fromMe": false},
            "pushName": "Test Customer",
            "messageType": "documentMessage",
            "message": {"documentMessage": {
                "mimetype": mimetype,
                "fileName": name,
                "caption": caption,
                "url": "https://mmg.whatsapp.net/v/t62.7118-24/fake",
                "directPath": "/v/t62.7118-24/fake",
                "mediaKey": "fake-media-key"
            }},
            "messageTimestamp": 1795177000
        }
    })
}

fn state_event(state: &str) -> Value {
    json!({
        "event": "connection.update",
        "instance": "loja",
        "apikey": EVOLUTION_KEY,
        "data": {"state": state}
    })
}

fn no_client_data(response: &Response) {
    assert!(
        !response.raw.contains(PHONE),
        "telefone na resposta: {}",
        response.raw
    );
    assert!(!response.raw.contains("@s.whatsapp.net"), "JID na resposta");
    assert!(!response.raw.contains(EVOLUTION_KEY), "chave na resposta");
    assert!(
        !response.raw.contains(WEBHOOK_SECRET),
        "secret in the response"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn text_records_inbox_conversation_and_message_and_redelivery_does_not_duplicate() {
    let c = Scenario::new("texto").await;
    let first = c
        .deliver(text_event("MSG-TXT-1", "Hi, I want a quote"))
        .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.raw);
    assert_eq!(first.body["situation"], "new");
    no_client_data(&first);

    assert_eq!(c.pending_count(), 1, "one entry in the inbox");
    let conversations = c.conversations();
    assert_eq!(conversations.len(), 1, "one conversation for the contact");
    assert_eq!(conversations[0].channel, "whatsapp");
    assert_eq!(conversations[0].agent_id, c.agent);
    assert_eq!(conversations[0].external_peer.as_deref(), Some(PHONE));
    assert_eq!(
        c.store
            .messages()
            .count_rows(c.org, conversations[0].id)
            .expect("counts messages"),
        1
    );

    let reentrega = c
        .deliver(text_event("MSG-TXT-1", "Hi, I want a quote"))
        .await;
    assert_eq!(reentrega.status, StatusCode::OK, "{}", reentrega.raw);
    assert_eq!(reentrega.body["situation"], "duplicate");
    assert_eq!(reentrega.body["entry_id"], first.body["entry_id"]);
    assert_eq!(reentrega.body["message_id"], first.body["message_id"]);
    assert_eq!(
        c.pending_count(),
        1,
        "the redelivery does not duplicate the entry"
    );
    assert_eq!(
        c.store
            .messages()
            .count_rows(c.org, conversations[0].id)
            .expect("counts messages"),
        1,
        "the redelivery does not duplicate the message"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_or_wrong_secret_gives_401_without_recording() {
    let c = Scenario::new("secret").await;
    let org = c.org.to_string();

    let missing_secret = c
        .webhook("loja", &org, None, text_event("MSG-SEG-1", "oi"))
        .await;
    assert_eq!(missing_secret.status, StatusCode::UNAUTHORIZED);
    assert_eq!(missing_secret.body["code"], "webhook_not_authorized");

    let wrong = c
        .webhook(
            "loja",
            &org,
            Some("segredo-errado"),
            text_event("MSG-SEG-2", "oi"),
        )
        .await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    assert_eq!(missing_secret.body["message"], wrong.body["message"]);

    let without_env = c
        .webhook(
            "without-secret",
            &org,
            Some(WEBHOOK_SECRET),
            text_event("MSG-SEG-3", "oi"),
        )
        .await;
    assert_eq!(without_env.status, StatusCode::UNAUTHORIZED);

    assert_eq!(
        c.pending_count(),
        0,
        "nothing enters without the right secret"
    );
    assert!(c.conversations().is_empty(), "nenhuma conversa aberta");
    no_client_data(&missing_secret);
    no_client_data(&wrong);
}

#[tokio::test(flavor = "multi_thread")]
async fn unconfigured_instance_or_org_gives_404() {
    let c = Scenario::new("instance").await;
    let org = c.org.to_string();

    let other = c
        .webhook(
            "other-instance",
            &org,
            Some(WEBHOOK_SECRET),
            text_event("MSG-404-1", "oi"),
        )
        .await;
    assert_eq!(other.status, StatusCode::NOT_FOUND);
    assert_eq!(other.body["code"], "not_found");

    let unknown_org = c
        .webhook(
            "loja",
            "nao-e-um-id",
            Some(WEBHOOK_SECRET),
            text_event("MSG-404-2", "oi"),
        )
        .await;
    assert_eq!(unknown_org.status, StatusCode::NOT_FOUND);
    assert_eq!(c.pending_count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_integration_gives_404_for_message_and_200_without_creating_for_state() {
    let c = Scenario::new("integration").await;
    let org = c.org.to_string();

    let message = c
        .webhook(
            "orfa",
            &org,
            Some(WEBHOOK_SECRET),
            text_event("MSG-ORF-1", "oi"),
        )
        .await;
    assert_eq!(message.status, StatusCode::NOT_FOUND, "{}", message.raw);
    assert_eq!(
        c.pending_count(),
        0,
        "a message without an owning agent does not enter"
    );

    let state = c
        .webhook("orfa", &org, Some(WEBHOOK_SECRET), state_event("open"))
        .await;
    assert_eq!(state.status, StatusCode::OK, "{}", state.raw);
    assert_eq!(state.body["effect"], "integration_missing");

    let integrations = c
        .store
        .list_integrations(
            c.org,
            c.agent,
            Page {
                after: None,
                limit: 50,
            },
        )
        .expect("lists integrations");
    assert_eq!(
        integrations.len(),
        1,
        "the state did not create a new integration"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn connection_state_updates_integration_without_bumping_version() {
    let c = Scenario::new("state").await;

    let open = c.deliver(state_event("open")).await;
    assert_eq!(open.status, StatusCode::OK, "{}", open.raw);
    assert_eq!(open.body["effect"], "state");
    let after_open = c
        .store
        .get_integration(c.org, c.agent, c.integration)
        .expect("reads the integration");
    assert_eq!(after_open.connection_state, "connected");
    assert_eq!(
        after_open.version, 1,
        "connection state does not raise the version"
    );

    let closed = c.deliver(state_event("close")).await;
    assert_eq!(closed.status, StatusCode::OK);
    let after_closed = c
        .store
        .get_integration(c.org, c.agent, c.integration)
        .expect("reads the integration");
    assert_eq!(after_closed.connection_state, "disconnected");
}

#[tokio::test(flavor = "multi_thread")]
async fn image_becomes_attachment_with_blob_on_disk_and_redelivery_does_not_download_again() {
    let c = Scenario::new("imagem").await;
    let first = c.deliver(image_event("MSG-IMG-1", "product photo")).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.raw);
    assert_eq!(c.downloads.load(Ordering::SeqCst), 1, "one media download");

    let message = Scenario::message_id(&first);
    let attachments = c
        .store
        .messages()
        .attachments(c.org, message)
        .expect("lists attachments");
    assert_eq!(attachments.len(), 1, "a imagem virou um anexo");
    assert_eq!(attachments[0].mime, "image/png");
    assert_eq!(attachments[0].extraction_status, "skipped");
    assert!(attachments[0].size_bytes > 0);
    assert!(
        attachments[0].stored_at.is_some(),
        "the local copy is the store on the disk backend"
    );

    let blob = c
        .folder
        .join("dados")
        .join("blobs")
        .join(&attachments[0].blob_path);
    assert!(blob.is_file(), "blob written in {}", blob.display());
    assert_eq!(
        fs::metadata(&blob).expect("metadados do blob").len(),
        attachments[0].size_bytes
    );

    let text = c
        .store
        .messages()
        .get(c.org, c.conversations()[0].id, message)
        .expect("reads the message");
    assert_eq!(
        text.text, "product photo",
        "the caption is the message text"
    );

    let reentrega = c.deliver(image_event("MSG-IMG-1", "product photo")).await;
    assert_eq!(reentrega.status, StatusCode::OK);
    assert_eq!(reentrega.body["situation"], "duplicate");
    assert_eq!(
        c.downloads.load(Ordering::SeqCst),
        1,
        "the redelivery does not download again"
    );
    assert_eq!(
        c.store
            .messages()
            .attachments(c.org, message)
            .expect("lists attachments")
            .len(),
        1
    );
    let payload = c.one_row(
        "SELECT payload_json FROM inbox WHERE external_message_id = ?1",
        "MSG-IMG-1",
    );
    let payload = payload[0].clone().unwrap_or_default();
    for forbidden in ["mmg.", "directPath", "mediaKey", "fake-media-key"] {
        assert!(!payload.contains(forbidden), "payload leaked `{forbidden}`");
        assert!(
            !first.raw.contains(forbidden),
            "response leaked `{forbidden}`"
        );
    }
    no_client_data(&first);
}

#[tokio::test(flavor = "multi_thread")]
async fn expired_media_keeps_caption_and_adds_file_unavailable_history() {
    let c = Scenario::new("expirada").await;
    let response = c
        .deliver(image_event(
            "MSG-EXP-1",
            "the caption follows even without the image",
        ))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["situation"], "new");
    assert_eq!(
        c.downloads.load(Ordering::SeqCst),
        1,
        "it tried to download once"
    );

    let message = Scenario::message_id(&response);
    let stored = c
        .store
        .messages()
        .get(c.org, c.conversations()[0].id, message)
        .expect("reads the message");
    assert_eq!(
        stored.text,
        format!(
            "the caption follows even without the image\n{}",
            poph_types::UnsupportedContent::FileUnavailable.history_text()
        )
    );
    assert!(
        c.store
            .messages()
            .attachments(c.org, message)
            .expect("lists attachments")
            .is_empty(),
        "without an attachment when the media expired"
    );
    assert_eq!(c.pending_count(), 1, "the message entered the inbox");
}

#[tokio::test(flavor = "multi_thread")]
async fn retried_media_fetch_failure_stores_attachment_and_keeps_caption() {
    let c = Scenario::new("media-fetch-retried").await;
    let response = c
        .deliver(image_event("MSG-RETRY-1", "photo after retry"))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["situation"], "new");
    assert_eq!(
        c.downloads.load(Ordering::SeqCst),
        2,
        "the media fetch failure was retried once"
    );
    let message = Scenario::message_id(&response);
    let attachments = c
        .store
        .messages()
        .attachments(c.org, message)
        .expect("lists attachments");
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0].mime, "image/png");
    assert_eq!(attachments[0].extraction_status, "skipped");
    assert!(attachments[0].stored_at.is_some());
    let blob = c
        .folder
        .join("dados")
        .join("blobs")
        .join(&attachments[0].blob_path);
    assert!(blob.is_file());
    assert_eq!(
        fs::metadata(&blob).expect("blob metadata").len(),
        attachments[0].size_bytes
    );
    let stored = c
        .store
        .messages()
        .get(c.org, c.conversations()[0].id, message)
        .expect("reads the message");
    assert_eq!(stored.text, "photo after retry");
    no_client_data(&response);
}

#[tokio::test(flavor = "multi_thread")]
async fn exhausted_media_fetch_failure_records_history_after_bounded_attempts() {
    let c = Scenario::new("media-fetch-exhausted").await;
    let response = c
        .deliver(image_event("MSG-EXHAUST-1", "could not be fetched"))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["situation"], "new");
    assert_eq!(
        c.downloads.load(Ordering::SeqCst),
        poph_evolution::client::MEDIA_DOWNLOAD_RETRIES as usize + 1,
        "the retries are bounded"
    );
    let message = Scenario::message_id(&response);
    let stored = c
        .store
        .messages()
        .get(c.org, c.conversations()[0].id, message)
        .expect("reads the message");
    assert_eq!(
        stored.text,
        format!(
            "could not be fetched\n{}",
            poph_types::UnsupportedContent::FileUnavailable.history_text()
        )
    );
    assert!(
        c.store
            .messages()
            .attachments(c.org, message)
            .expect("lists attachments")
            .is_empty()
    );
    assert_eq!(c.pending_count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn permanent_media_400_is_not_retried_and_records_history() {
    let c = Scenario::new("media-permanent-400").await;
    let response = c
        .deliver(image_event("MSG-PERMANENT-400", "invalid media"))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["situation"], "new");
    assert_eq!(
        c.downloads.load(Ordering::SeqCst),
        1,
        "the unrelated 400 is not retried"
    );
    let message = Scenario::message_id(&response);
    let stored = c
        .store
        .messages()
        .get(c.org, c.conversations()[0].id, message)
        .expect("reads the message");
    assert_eq!(
        stored.text,
        format!(
            "invalid media\n{}",
            poph_types::UnsupportedContent::FileUnavailable.history_text()
        )
    );
    assert!(
        c.store
            .messages()
            .attachments(c.org, message)
            .expect("lists attachments")
            .is_empty()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn unaccepted_document_becomes_file_history_without_download() {
    let c = Scenario::new("documento-recusado").await;
    let response = c
        .deliver(document_event(
            "MSG-ZIP-1",
            "application/zip",
            "package.zip",
            "the archive",
        ))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["situation"], "new");
    assert_eq!(
        c.downloads.load(Ordering::SeqCst),
        0,
        "an unaccepted document is not downloaded"
    );
    let message = Scenario::message_id(&response);
    let stored = c
        .store
        .messages()
        .get(c.org, c.conversations()[0].id, message)
        .expect("reads the message");
    assert_eq!(
        stored.text,
        format!(
            "the archive\n{}",
            poph_types::UnsupportedContent::File.history_text()
        )
    );
    assert!(
        c.store
            .messages()
            .attachments(c.org, message)
            .expect("lists attachments")
            .is_empty()
    );
    assert_eq!(c.pending_count(), 1);
    for forbidden in ["mmg.", "directPath", "mediaKey", "fake-media-key"] {
        assert!(!response.raw.contains(forbidden));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn declared_size_above_limit_is_not_downloaded_and_adds_history() {
    let c = Scenario::new("declarado-grande").await;
    let mut event = image_event("MSG-BIG-1", "too large to fetch");
    event["data"]["message"]["imageMessage"]["fileLength"] = json!(20_971_521u64);
    let response = c.deliver(event).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["situation"], "new");
    assert_eq!(
        c.downloads.load(Ordering::SeqCst),
        0,
        "the declared size above the configured limit skips the download"
    );
    let message = Scenario::message_id(&response);
    let stored = c
        .store
        .messages()
        .get(c.org, c.conversations()[0].id, message)
        .expect("reads the message");
    assert_eq!(
        stored.text,
        format!(
            "too large to fetch\n{}",
            poph_types::UnsupportedContent::FileTooLarge.history_text()
        )
    );
    assert!(
        c.store
            .messages()
            .attachments(c.org, message)
            .expect("lists attachments")
            .is_empty()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn recording_failure_gives_503_and_later_redelivery_enters_whole() {
    let c = Scenario::new("failure").await;

    {
        let connection =
            rusqlite::Connection::open(c.store.harness_path()).expect("opens the database");
        connection
            .execute_batch(
                "CREATE TRIGGER falha_teste BEFORE INSERT ON messages
                 BEGIN SELECT RAISE(ABORT, 'falha simulada'); END;",
            )
            .expect("creates the failure trigger");
    }

    let failure = c
        .deliver(text_event("MSG-FALHA-1", "hi with failure"))
        .await;
    assert_eq!(
        failure.status,
        StatusCode::SERVICE_UNAVAILABLE,
        "{}",
        failure.raw
    );
    assert_eq!(failure.body["code"], "unavailable");
    assert_eq!(
        c.pending_count(),
        0,
        "the inbox goes back too: nothing stays half done"
    );
    no_client_data(&failure);

    {
        let connection =
            rusqlite::Connection::open(c.store.harness_path()).expect("opens the database");
        connection
            .execute_batch("DROP TRIGGER falha_teste;")
            .expect("removes the trigger");
    }

    let reenvio = c
        .deliver(text_event("MSG-FALHA-1", "hi with failure"))
        .await;
    assert_eq!(reenvio.status, StatusCode::OK, "{}", reenvio.raw);
    assert_eq!(reenvio.body["situation"], "new");
    assert_eq!(c.pending_count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn body_that_is_not_json_object_gives_400() {
    let c = Scenario::new("corpo").await;
    let org = c.org.to_string();
    let response = c
        .client
        .post(format!("{}/webhook/evolution/{org}/loja", c.base))
        .header("X-Evolution-Webhook-Secret", WEBHOOK_SECRET)
        .body("this is not json")
        .send()
        .await
        .expect("resposta");
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let text = response.text().await.expect("corpo");
    assert!(text.contains("invalid_request"), "API error format: {text}");
    assert_eq!(c.pending_count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn event_without_effect_gives_200_and_records_nothing() {
    let c = Scenario::new("without-effect").await;
    let response = c
        .deliver(json!({"event": "send.message", "instance": "loja", "data": {}}))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["effect"], "none");
    assert_eq!(c.pending_count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn logs_and_responses_carry_no_phone_or_key() {
    let c = Scenario::new("logs").await;
    let response = c
        .deliver(text_event("MSG-LOG-1", "oi, sou o cliente de teste"))
        .await;
    assert_eq!(response.status, StatusCode::OK);
    let refusal = c
        .webhook(
            "loja",
            &c.org.to_string(),
            Some("nada"),
            text_event("MSG-LOG-2", "oi"),
        )
        .await;
    assert_eq!(refusal.status, StatusCode::UNAUTHORIZED);

    tokio::time::sleep(Duration::from_millis(50)).await;
    let registration = String::from_utf8_lossy(&captured_logs().lock().unwrap()).into_owned();
    assert!(
        registration.contains("WhatsApp message recorded"),
        "the log capture must have seen the delivery"
    );
    for forbidden in [
        PHONE,
        "@s.whatsapp.net",
        EVOLUTION_KEY,
        WEBHOOK_SECRET,
        "oi, sou o cliente de teste",
    ] {
        assert!(!registration.contains(forbidden), "log vazou `{forbidden}`");
    }
    no_client_data(&response);
    no_client_data(&refusal);
}

#[tokio::test(flavor = "multi_thread")]
async fn connection_state_leaves_one_log_line_with_new_state() {
    let c = Scenario::new("log-estado").await;
    let response = c.deliver(state_event("open")).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["effect"], "state");

    tokio::time::sleep(Duration::from_millis(50)).await;
    let registration = String::from_utf8_lossy(&captured_logs().lock().unwrap()).into_owned();
    let line = registration
        .lines()
        .find(|line| {
            line.contains("WhatsApp connection state updated") && line.contains(&c.org.to_string())
        })
        .unwrap_or_default()
        .to_owned();
    assert!(!line.is_empty(), "the state update left no log line");
    assert!(
        line.contains("connected"),
        "the line does not say the new state: {line}"
    );
    assert!(
        line.contains("loja"),
        "the line does not say the instance: {line}"
    );
    for forbidden in [PHONE, "@s.whatsapp.net", EVOLUTION_KEY, WEBHOOK_SECRET] {
        assert!(!registration.contains(forbidden), "log vazou `{forbidden}`");
    }
    no_client_data(&response);
}

fn config_with_instances(instances: Vec<EvolutionInstanceConfig>) -> HarnessConfig {
    HarnessConfig {
        evolution: Some(EvolutionConfig {
            url_base: "http://127.0.0.1:18081".to_owned(),
            webhook_base_url: None,
            instances,
        }),
        ..Default::default()
    }
}

fn instance(secret_env: &str) -> EvolutionInstanceConfig {
    EvolutionInstanceConfig {
        org_id: OrgId::generate().to_string(),
        instance: "loja".to_owned(),
        integration_id: IntegrationId::generate().to_string(),
        secret_env: secret_env.to_owned(),
    }
}

#[test]
fn configuration_reads_secret_from_variable_name_and_rejects_unsafe_name() {
    let config = config_with_instances(vec![instance("POPH_EVO_SECRET_STORE")]);
    config.validate().expect("valid configuration");
    assert_eq!(config.media.max_file_bytes, 20_971_520);

    let with_value = channels_from_config(
        &config,
        Some(Secret::new(EVOLUTION_KEY.to_owned())),
        &|name| (name == "POPH_EVO_SECRET_STORE").then(|| "  valor-do-segredo  ".to_owned()),
    )
    .expect("canais");
    assert_eq!(with_value.len(), 1);
    assert!(with_value[0].secret.is_some());
    assert_eq!(with_value[0].attachment_limit, 20_971_520);
    assert!(
        with_value[0].client.is_some(),
        "with a key, the instance downloads media"
    );

    let without_value = channels_from_config(&config, None, &|_| None).expect("canais");
    assert!(
        without_value[0].secret.is_none(),
        "a missing variable becomes an instance without a secret"
    );
    assert!(
        without_value[0].client.is_none(),
        "without a key, it does not download media"
    );

    let mut lowercase = config_with_instances(vec![instance("poph_evo_secret")]);
    assert!(
        lowercase.validate().is_err(),
        "a variable name in lowercase is refused"
    );
    lowercase.evolution.as_mut().unwrap().instances[0].secret_env = "POPH_EVO_OK".to_owned();
    lowercase.evolution.as_mut().unwrap().instances[0].instance = "loja/../x".to_owned();
    assert!(
        lowercase.validate().is_err(),
        "an instance name with a slash is refused"
    );
}

#[test]
fn channel_attachment_limit_comes_from_the_media_configuration() {
    let mut config = config_with_instances(vec![instance("POPH_EVO_SECRET_LIMIT")]);
    config.media.max_file_bytes = 4_096;
    let channels = channels_from_config(
        &config,
        Some(Secret::new(EVOLUTION_KEY.to_owned())),
        &|_| Some("test-secret-value".to_owned()),
    )
    .expect("canais");
    assert_eq!(channels.len(), 1);
    assert_eq!(channels[0].attachment_limit, 4_096);
}

#[test]
fn configuration_rejects_repeated_instance_in_same_org() {
    let one = instance("POPH_EVO_A");
    let mut repeated = one.clone();
    repeated.integration_id = IntegrationId::generate().to_string();
    let config = config_with_instances(vec![one, repeated]);
    assert!(config.validate().is_err());
}

#[test]
fn invalid_id_message_does_not_pass_configuration() {
    let mut config = config_with_instances(vec![instance("POPH_EVO_A")]);
    config.evolution.as_mut().unwrap().instances[0].org_id = "nao-e-um-id".to_owned();
    assert!(config.validate().is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn real_evolution_223_bodies_change_right_state() {
    let c = Scenario::new("formato-real").await;

    let qr = c
        .deliver(json!({
            "event": "qrcode.updated",
            "instance": "loja",
            "data": {"qrcode": {
                "instance": "loja",
                "pairingCode": null,
                "code": "2@teste-codigo-de-qr",
                "base64": "data:image/png;base64,iVBORw0KGgo="
            }},
            "destination": "http://harness.test/webhook/evolution/x/store",
            "date_time": "2026-11-20T08:34:28.673Z",
            "server_url": "http://127.0.0.1:18081",
            "apikey": EVOLUTION_KEY
        }))
        .await;
    assert_eq!(qr.status, StatusCode::OK, "{}", qr.raw);
    assert_eq!(qr.body["effect"], "state");
    let waiting = c
        .store
        .get_integration(c.org, c.agent, c.integration)
        .expect("reads the integration");
    assert_eq!(waiting.connection_state, "awaiting_scan");

    let conectando = c
        .deliver(json!({
            "event": "connection.update",
            "instance": "loja",
            "data": {"instance": "loja", "state": "connecting", "statusReason": 200},
            "destination": "http://harness.test/webhook/evolution/x/store",
            "server_url": "http://127.0.0.1:18081",
            "apikey": EVOLUTION_KEY
        }))
        .await;
    assert_eq!(conectando.status, StatusCode::OK, "{}", conectando.raw);
    let after = c
        .store
        .get_integration(c.org, c.agent, c.integration)
        .expect("reads the integration");
    assert_eq!(after.connection_state, "awaiting_scan");

    let closed = c
        .deliver(json!({
            "event": "connection.update",
            "instance": "loja",
            "data": {"instance": "loja", "state": "close", "statusReason": 401},
            "apikey": EVOLUTION_KEY
        }))
        .await;
    assert_eq!(closed.status, StatusCode::OK, "{}", closed.raw);
    let disconnected = c
        .store
        .get_integration(c.org, c.agent, c.integration)
        .expect("reads the integration");
    assert_eq!(disconnected.connection_state, "disconnected");
    no_client_data(&qr);
    assert!(
        !qr.raw.contains("2@teste-codigo-de-qr"),
        "the QR code does not come back in the response"
    );
}

fn event_with_name(id: &str, text: &str, name: Value) -> Value {
    let mut body = text_event(id, text);
    body["data"]["pushName"] = name;
    body
}

#[tokio::test(flavor = "multi_thread")]
async fn push_name_creates_conversation_with_customer_name() {
    let c = Scenario::new("nome-criar").await;
    let response = c
        .deliver(event_with_name("MSG-NOME-1", "oi", json!("Test Customer")))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    no_client_data(&response);

    let conversations = c.conversations();
    assert_eq!(conversations.len(), 1);
    assert_eq!(
        conversations[0].customer_name.as_deref(),
        Some("Test Customer")
    );
    assert_eq!(
        conversations[0].version, 1,
        "the name does not raise the version"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn last_push_name_wins_without_erasing_when_message_has_no_name() {
    let c = Scenario::new("nome-vence").await;
    c.deliver(event_with_name("MSG-NV-1", "oi", json!("Test Customer")))
        .await;
    c.deliver(event_with_name(
        "MSG-NV-2",
        "de novo",
        json!("Cliente Novo"),
    ))
    .await;
    assert_eq!(
        c.conversations()[0].customer_name.as_deref(),
        Some("Cliente Novo")
    );

    let without_name = text_event("MSG-NV-3", "without name");
    let mut without_name = without_name;
    without_name["data"]
        .as_object_mut()
        .expect("dados")
        .remove("pushName");
    c.deliver(without_name).await;
    let conversation = &c.conversations()[0];
    assert_eq!(conversation.customer_name.as_deref(), Some("Cliente Novo"));
    assert_eq!(conversation.version, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn push_name_is_cleaned_before_storing() {
    let c = Scenario::new("nome-limpo").await;
    let raw_name = format!("  Ana\u{200B} Maria \u{202E}\n{}", "x".repeat(150));
    c.deliver(event_with_name("MSG-LIMPO-1", "oi", json!(raw_name)))
        .await;
    let name = c.conversations()[0]
        .customer_name
        .clone()
        .expect("nome gravado");
    assert!(name.starts_with("Ana Maria x"), "{name}");
    assert_eq!(name.chars().count(), 100, "corta em 100 caracteres");
    assert!(!name.contains('\u{200B}') && !name.contains('\u{202E}'));
}

#[tokio::test(flavor = "multi_thread")]
async fn group_and_device_echo_do_not_record_name() {
    let c = Scenario::new("nome-grupo").await;

    let mut group = event_with_name("MSG-GRP-1", "oi do grupo", json!("Membro do Grupo"));
    group["data"]["key"]["remoteJid"] = json!("120363000000000000@g.us");
    let response = c.deliver(group).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let conversations = c.conversations();
    assert_eq!(
        conversations.len(),
        1,
        "the group opens its own conversation"
    );
    assert_eq!(conversations[0].customer_name, None);

    let mut eco = event_with_name("MSG-ECO-1", "echo", json!("Dono da Loja"));
    eco["data"]["key"]["fromMe"] = json!(true);
    c.deliver(eco).await;
    assert_eq!(
        c.conversations().len(),
        1,
        "the echo does not open a conversation"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn name_recording_failure_does_not_stop_message_from_entering() {
    let c = Scenario::new("nome-falha-webhook").await;
    {
        let connection =
            rusqlite::Connection::open(c.store.harness_path()).expect("opens the database");
        connection
            .execute_batch(
                "CREATE TRIGGER falha_nome BEFORE UPDATE OF client_name ON conversations
                 BEGIN SELECT RAISE(ABORT, 'falha simulada'); END;",
            )
            .expect("creates the failure trigger");
    }

    let failure = c
        .deliver(event_with_name(
            "MSG-FN-1",
            "hi with a failure on the name",
            json!("Test Customer"),
        ))
        .await;
    assert_eq!(failure.status, StatusCode::OK, "{}", failure.raw);
    assert_eq!(failure.body["situation"], "new");
    assert_eq!(c.pending_count(), 1, "the message entered the inbox");
    assert_eq!(
        c.conversations()[0].customer_name,
        None,
        "the name was left for later"
    );

    {
        let connection =
            rusqlite::Connection::open(c.store.harness_path()).expect("opens the database");
        connection
            .execute_batch("DROP TRIGGER falha_nome;")
            .expect("removes the trigger");
    }
    c.deliver(event_with_name(
        "MSG-FN-2",
        "here it goes",
        json!("Test Customer"),
    ))
    .await;
    assert_eq!(
        c.conversations()[0].customer_name.as_deref(),
        Some("Test Customer")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn customer_name_appears_in_no_log_or_response() {
    const NAME: &str = "NOME-CANARIO-MX32-Zeca";
    let c = Scenario::new("nome-canario").await;
    let response = c
        .deliver(event_with_name("MSG-CAN-1", "hi, canary", json!(NAME)))
        .await;
    assert_eq!(response.status, StatusCode::OK);
    assert!(!response.raw.contains(NAME), "nome na resposta");

    {
        let connection =
            rusqlite::Connection::open(c.store.harness_path()).expect("opens the database");
        connection
            .execute_batch(
                "CREATE TRIGGER falha_canario BEFORE UPDATE OF client_name ON conversations
                 BEGIN SELECT RAISE(ABORT, 'falha simulada'); END;",
            )
            .expect("creates the failure trigger");
    }
    c.deliver(event_with_name(
        "MSG-CAN-2",
        "other",
        json!("OTHER-CANARY-MX32"),
    ))
    .await;

    tokio::time::sleep(Duration::from_millis(50)).await;
    let registration = String::from_utf8_lossy(&captured_logs().lock().unwrap()).into_owned();
    assert!(
        registration.contains("WhatsApp message recorded"),
        "the log capture must have seen the delivery"
    );
    assert!(
        !registration.contains(NAME),
        "the customer name leaked into the log"
    );
    assert!(
        !registration.contains("OTHER-CANARY-MX32"),
        "the customer name leaked into the log on the failure"
    );
}

fn device_event(id: &str, text: &str) -> Value {
    let mut body = text_event(id, text);
    body["data"]["key"]["fromMe"] = json!(true);
    body
}

#[tokio::test(flavor = "multi_thread")]
async fn device_message_records_once_and_pauses_agent() {
    let c = Scenario::new("device").await;
    c.enable_matrix();

    let response = c
        .deliver(device_event("MSG-AP-1", "I already answered on my phone"))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["effect"], "device");
    assert_eq!(response.body["situation"], "new");
    let conversation = response.body["conversation_id"]
        .as_str()
        .expect("conversa na resposta")
        .to_owned();

    let message = c.one_row(
        "SELECT direction, role, origin, turn_id, text FROM messages WHERE external_id = ?1",
        "MSG-AP-1",
    );
    assert_eq!(message[0].as_deref(), Some("out"), "direction");
    assert_eq!(message[1].as_deref(), Some("assistant"), "papel");
    assert_eq!(message[2].as_deref(), Some("device"), "origem");
    assert_eq!(message[3], None, "without turn");
    assert_eq!(
        message[4].as_deref(),
        Some("I already answered on my phone")
    );

    let state = c.one_row(
        "SELECT status, version FROM conversations WHERE id = ?1",
        &conversation,
    );
    assert_eq!(state[0].as_deref(), Some("transferred"));
    assert_eq!(state[1].as_deref(), Some("2"));

    assert_eq!(c.pending_count(), 0, "inbox without the device message");
    assert_eq!(c.count("SELECT COUNT(*) FROM outbox"), 0, "outbox vazia");

    let audit = c.one_row(
        "SELECT actor_kind, action FROM audit_log WHERE entity_id = ?1",
        &conversation,
    );
    assert_eq!(audit[0].as_deref(), Some("system"));
    assert_eq!(audit[1].as_deref(), Some("device_takeover"));

    let repeated = c
        .deliver(device_event("MSG-AP-1", "I already answered on my phone"))
        .await;
    assert_eq!(repeated.status, StatusCode::OK, "{}", repeated.raw);
    assert_eq!(repeated.body["situation"], "duplicate");
    assert_eq!(
        c.count("SELECT COUNT(*) FROM messages"),
        1,
        "without duplicating"
    );
    assert_eq!(
        c.count("SELECT COUNT(*) FROM conversations"),
        1,
        "without opening another conversation"
    );
    assert_eq!(
        c.count("SELECT COUNT(*) FROM audit_log WHERE action = 'device_takeover'"),
        1,
        "a single audit"
    );
    assert_eq!(c.pending_count(), 0);
    assert_eq!(c.count("SELECT COUNT(*) FROM outbox"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn echo_of_own_send_is_discarded() {
    let c = Scenario::new("aparelho-eco").await;
    c.enable_matrix();

    c.deliver(text_event("MSG-C-1", "oi")).await;
    let conversation = c.conversations()[0].id.to_string();

    {
        let connection = rusqlite::Connection::open(c.store.harness_path()).expect("banco");
        connection
            .execute(
                "INSERT INTO outbox
                    (id, org_id, conversation_id, turn_id, seq, kind, payload_json, state,
                     attempts, created_at, sent_at, external_message_id)
                 VALUES ('out-eco-1', ?1, ?2, 'turno-eco-1', 0, 'text', '{\"text\":\"oi\"}',
                     'sent', 1, 1795177000000, 1795177000000, 'EVO-ECO-1')",
                rusqlite::params![c.org.to_string(), &conversation],
            )
            .expect("grava o envio confirmado");
    }

    let eco = c.deliver(device_event("EVO-ECO-1", "oi")).await;
    assert_eq!(eco.status, StatusCode::OK, "{}", eco.raw);
    assert_eq!(eco.body["effect"], "echo");

    assert_eq!(
        c.count("SELECT COUNT(*) FROM messages"),
        1,
        "without a new message"
    );
    assert_eq!(c.count("SELECT COUNT(*) FROM conversations"), 1);
    assert_eq!(
        c.count("SELECT COUNT(*) FROM outbox"),
        1,
        "without a new sending"
    );
    assert_eq!(
        c.count("SELECT COUNT(*) FROM audit_log WHERE action = 'device_takeover'"),
        0,
        "the echo does not pause the agent"
    );
    let state = c.one_row(
        "SELECT status FROM conversations WHERE id = ?1",
        &conversation,
    );
    assert_eq!(
        state[0].as_deref(),
        Some("open"),
        "the conversation stays open"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn org_without_module_keeps_discarding_from_me() {
    let c = Scenario::new("device-without-module").await;

    let response = c
        .deliver(device_event("MSG-AP-2", "digitada no celular"))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["effect"], "none");

    assert_eq!(c.count("SELECT COUNT(*) FROM messages"), 0, "nada gravado");
    assert_eq!(c.count("SELECT COUNT(*) FROM conversations"), 0);
    assert_eq!(c.count("SELECT COUNT(*) FROM outbox"), 0);
    assert_eq!(c.pending_count(), 0, "nada na inbox");
    assert_eq!(
        c.count("SELECT COUNT(*) FROM audit_log WHERE action = 'device_takeover'"),
        0
    );
}

const CIPHER_TEST_VALUE: &str = "wa02-test-cipher-key";

type CapturedWebhookCalls = Arc<Mutex<Vec<(String, Option<String>, Value)>>>;
type FakeOwners = Arc<Mutex<HashMap<String, String>>>;
type FakeOpenInstances = Arc<Mutex<HashMap<String, ()>>>;
type FakeGates = Arc<Mutex<HashMap<String, Arc<FakeGate>>>>;

struct FakeGate {
    arrived: Semaphore,
    release: Semaphore,
    hold_once: AtomicBool,
}

#[derive(Clone)]
struct FakeWebhookCapture {
    calls: CapturedWebhookCalls,
    owners: FakeOwners,
    open_instances: FakeOpenInstances,
    gates: FakeGates,
}

async fn capture_set_webhook(
    State(fake): State<FakeWebhookCapture>,
    Path(instance): Path<String>,
    headers: axum::http::HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let secret = headers
        .get(SECRET_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    fake.calls
        .lock()
        .unwrap()
        .push((instance.clone(), secret, body));
    if instance == "fail-instance" {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"message": "fake failure"})),
        );
    }
    (StatusCode::OK, Json(json!({"ok": true})))
}

async fn fake_owner_phone(
    State(fake): State<FakeWebhookCapture>,
    Query(query): Query<HashMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    let Some(instance) = query.get("instanceName") else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"message": "missing instanceName"})),
        );
    };
    let owner = fake.owners.lock().unwrap().get(instance).cloned();
    let gate = fake.gates.lock().unwrap().get(instance).cloned();
    let Some(owner) = owner else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"message": "unknown instance"})),
        );
    };
    if let Some(gate) = gate
        && gate.hold_once.swap(false, Ordering::SeqCst)
    {
        gate.arrived.add_permits(1);
        let _ = gate.release.acquire().await;
    }
    (
        StatusCode::OK,
        Json(json!([{
            "name": instance,
            "ownerJid": format!("{owner}@s.whatsapp.net"),
        }])),
    )
}

async fn fake_connection_state(
    State(fake): State<FakeWebhookCapture>,
    Path(instance): Path<String>,
) -> (StatusCode, Json<Value>) {
    if fake.open_instances.lock().unwrap().contains_key(&instance) {
        (
            StatusCode::OK,
            Json(json!({"instance": {"instanceName": instance, "state": "open"}})),
        )
    } else {
        (
            StatusCode::NOT_FOUND,
            Json(json!({"message": "unknown instance"})),
        )
    }
}

async fn start_fake_evolution_capturing() -> (
    String,
    CapturedWebhookCalls,
    FakeOwners,
    FakeOpenInstances,
    FakeGates,
) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let owners: FakeOwners = Arc::new(Mutex::new(HashMap::new()));
    let open_instances: FakeOpenInstances = Arc::new(Mutex::new(HashMap::new()));
    let gates: FakeGates = Arc::new(Mutex::new(HashMap::new()));
    let router = Router::new()
        .route("/webhook/set/{instance}", post(capture_set_webhook))
        .route("/instance/fetchInstances", get(fake_owner_phone))
        .route(
            "/instance/connectionState/{instance}",
            get(fake_connection_state),
        )
        .with_state(FakeWebhookCapture {
            calls: Arc::clone(&calls),
            owners: Arc::clone(&owners),
            open_instances: Arc::clone(&open_instances),
            gates: Arc::clone(&gates),
        });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port of the capturing fake Evolution");
    let address = listener
        .local_addr()
        .expect("address of the capturing fake");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (
        format!("http://{address}"),
        calls,
        owners,
        open_instances,
        gates,
    )
}

struct DbScenario {
    base: String,
    client: Client,
    folder: PathBuf,
    store: Arc<Store>,
    state: ServerState,
    org: OrgId,
    agent: AgentId,
    integration: IntegrationId,
    archived_integration: Option<IntegrationId>,
    evolution_url: String,
    cipher: CipherKey,
    captured: CapturedWebhookCalls,
    owners: FakeOwners,
    open_instances: FakeOpenInstances,
    gates: FakeGates,
    disable: Option<oneshot::Sender<()>>,
}

impl DbScenario {
    async fn new(label: &str, webhook_base_url: Option<&str>) -> Self {
        Self::new_inner(label, webhook_base_url, false, true).await
    }

    async fn new_without_cipher(label: &str, webhook_base_url: Option<&str>) -> Self {
        Self::new_inner(label, webhook_base_url, false, false).await
    }

    async fn new_with_archived_declared(label: &str, webhook_base_url: Option<&str>) -> Self {
        Self::new_inner(label, webhook_base_url, true, true).await
    }

    async fn new_inner(
        label: &str,
        webhook_base_url: Option<&str>,
        archived_declared: bool,
        use_cipher: bool,
    ) -> Self {
        captured_logs();
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let folder = std::env::temp_dir().join(format!(
            "poph-webhook-db-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("dados")).expect("data folder");

        let (evolution_url, captured, owners, open_instances, gates) =
            start_fake_evolution_capturing().await;

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("dados");
        config.server.port = 7480;
        config.evolution = Some(EvolutionConfig {
            url_base: evolution_url.clone(),
            webhook_base_url: webhook_base_url.map(str::to_owned),
            instances: Vec::new(),
        });
        let salt = SaltString::generate(&mut OsRng);
        let hash = Argon2::default()
            .hash_password(ADMIN_TOKEN.as_bytes(), &salt)
            .expect("hashes the admin token")
            .to_string();
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "mwa02".to_owned(),
            hash,
        }];
        config.validate().expect("valid configuration");

        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let org = store
            .orgs()
            .create(NewOrg {
                name: "Loja Banco".to_owned(),
                slug: "loja-banco".to_owned(),
                config_json: String::new(),
            })
            .expect("creates the org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Atendente Banco".to_owned(),
                    slug: "atendente-banco".to_owned(),
                    ..Default::default()
                },
            )
            .expect("creates the agent")
            .id;
        let integration: IntegrationId = store
            .create_integration(org, agent, "whatsapp".to_owned(), "active".to_owned())
            .expect("creates the integration")
            .id
            .parse()
            .expect("integration id");

        let archived_integration = if archived_declared {
            Some(
                store
                    .create_integration(org, agent, "whatsapp".to_owned(), "archived".to_owned())
                    .expect("creates the archived integration")
                    .id
                    .parse()
                    .expect("archived integration id"),
            )
        } else {
            None
        };
        let declared: Vec<EvolutionChannel> = archived_integration
            .map(|archived| EvolutionChannel {
                org,
                instance: "archived-loja".to_owned(),
                integration: archived,
                secret: Some(Secret::new(WEBHOOK_SECRET.to_owned())),
                client: None,
                attachment_limit: ATTACHMENT_CAP,
            })
            .into_iter()
            .collect();

        let cipher = CipherKey::derive(CIPHER_TEST_VALUE).expect("cipher key");
        let runtime =
            EvolutionRuntime::new(evolution_url.clone(), Secret::new(EVOLUTION_KEY.to_owned()))
                .expect("Evolution runtime");
        let state = ServerState::new(Arc::clone(&store), config)
            .expect("server state")
            .with_encryption_key(use_cipher.then(|| cipher.clone()))
            .with_evolution_runtime(runtime)
            .with_evolution_channels(declared);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = listener.local_addr().expect("local address");
        let (disable, signal) = oneshot::channel();
        let serving_state = state.clone();
        tokio::spawn(async move {
            let _ = poph_server::serve_at(listener, serving_state, async {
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
            store,
            state,
            org,
            agent,
            integration,
            archived_integration,
            evolution_url,
            cipher,
            captured,
            owners,
            open_instances,
            gates,
            disable: Some(disable),
        };
        scenario.wait_until_up().await;
        scenario
    }

    async fn wait_until_up(&self) {
        for _ in 0..500 {
            if let Ok(r) = self
                .client
                .get(format!("{}/healthz", self.base))
                .send()
                .await
                && r.status().is_success()
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("server did not start");
    }

    fn derived_instance(&self) -> String {
        format!("poph-{}", self.integration.to_string().replace('-', ""))
    }

    fn derived_secret(&self) -> String {
        self.cipher
            .webhook_secret(self.org, self.integration)
            .expose()
            .clone()
    }

    async fn webhook(
        &self,
        instance: &str,
        org: &str,
        secret: Option<&str>,
        body: Value,
    ) -> Response {
        let mut http_request = self
            .client
            .post(format!("{}/webhook/evolution/{org}/{instance}", self.base));
        if let Some(secret) = secret {
            http_request = http_request.header(SECRET_HEADER, secret);
        }
        let response = http_request
            .json(&body)
            .send()
            .await
            .expect("webhook response");
        let status = response.status();
        let raw = response.text().await.expect("response body");
        let body = serde_json::from_str(&raw).unwrap_or(Value::Null);
        Response { status, body, raw }
    }

    async fn admin(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        if_match: Option<u64>,
    ) -> Response {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(ADMIN_TOKEN);
        if let Some(version) = if_match {
            request = request.header("If-Match", version.to_string());
        }
        if let Some(value) = body {
            request = request.json(&value);
        }
        let response = request.send().await.expect("admin HTTP request");
        let status = response.status();
        let raw = response.text().await.unwrap_or_default();
        let body = serde_json::from_str(&raw).unwrap_or(Value::Null);
        Response { status, body, raw }
    }

    fn pending_count(&self) -> u64 {
        self.store
            .inbox()
            .count_pending(self.org)
            .expect("inbox count")
    }
}

impl Drop for DbScenario {
    fn drop(&mut self) {
        if let Some(disable) = self.disable.take() {
            let _ = disable.send(());
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn effective_instance_name_prefers_configuration_then_declared_then_derived() {
    let integration = IntegrationId::generate();
    let derived = format!("poph-{}", integration.to_string().replace('-', ""));
    assert_eq!(
        effective_instance_name(
            &json!({"evolution_instance_name": " configured-name "}),
            Some("declared-name"),
            integration,
        ),
        "configured-name"
    );
    assert_eq!(
        effective_instance_name(&json!({}), Some(" declared-name "), integration),
        "declared-name"
    );
    assert_eq!(
        effective_instance_name(
            &json!({"evolution_instance_name": "  "}),
            Some("declared-name"),
            integration,
        ),
        "declared-name"
    );
    assert_eq!(
        effective_instance_name(&json!({}), None, integration),
        derived
    );
}

#[test]
fn webhook_base_url_validation_requires_absolute_http_url_with_host() {
    let mut config = config_with_instances(Vec::new());
    config
        .evolution
        .as_mut()
        .expect("evolution config")
        .webhook_base_url = Some("https://harness.example.test/".to_owned());
    config.validate().expect("absolute https URL is valid");

    for valid in [
        "http://192.0.2.10:18493",
        "https://harness.example.test/base/path/",
        "http://harness.example.test:8080",
    ] {
        let mut config = config_with_instances(Vec::new());
        config
            .evolution
            .as_mut()
            .expect("evolution config")
            .webhook_base_url = Some(valid.to_owned());
        config.validate().expect("valid webhook base URL");
    }

    for invalid in [
        "harness.example.test",
        "http://",
        "https://exa mple.test",
        "ftp://harness.example.test",
        "   ",
        "http://host?x=1",
        "http://host#f",
        "http://user@host",
        "http://host:banana",
        "http://host:99999",
        "http://host:",
        "http://user:pass@host:8080/path",
    ] {
        let mut config = config_with_instances(Vec::new());
        config
            .evolution
            .as_mut()
            .expect("evolution config")
            .webhook_base_url = Some(invalid.to_owned());
        assert!(config.validate().is_err(), "`{invalid}` must be refused");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn database_integration_without_declaration_receives_signed_message() {
    let c = DbScenario::new("receive", Some("http://harness.test")).await;
    let instance = c.derived_instance();
    let secret = c.derived_secret();
    let response = c
        .webhook(
            &instance,
            &c.org.to_string(),
            Some(&secret),
            text_event("MSG-DB-1", "Hi from the database channel"),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["situation"], "new");
    assert!(
        !response.raw.contains(&secret),
        "the derived secret is not in the response"
    );
    assert_eq!(c.pending_count(), 1, "one inbox row for that channel");
}

#[tokio::test(flavor = "multi_thread")]
async fn database_integration_rejects_other_org_secret_and_missing_header() {
    let c = DbScenario::new("reject", Some("http://harness.test")).await;
    let instance = c.derived_instance();
    let other_org_secret = c
        .cipher
        .webhook_secret(OrgId::generate(), c.integration)
        .expose()
        .clone();
    let wrong = c
        .webhook(
            &instance,
            &c.org.to_string(),
            Some(&other_org_secret),
            text_event("MSG-DB-2", "oi"),
        )
        .await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED, "{}", wrong.raw);

    let missing = c
        .webhook(
            &instance,
            &c.org.to_string(),
            None,
            text_event("MSG-DB-3", "oi"),
        )
        .await;
    assert_eq!(missing.status, StatusCode::UNAUTHORIZED, "{}", missing.raw);
    assert_eq!(c.pending_count(), 0, "nothing recorded");
}

#[tokio::test(flavor = "multi_thread")]
async fn database_integration_state_events_update_connection_state() {
    let c = DbScenario::new("state", Some("http://harness.test")).await;
    let instance = c.derived_instance();
    let secret = c.derived_secret();
    let org = c.org.to_string();

    let qr = json!({
        "event": "qrcode.updated",
        "instance": instance,
        "data": {"qrcode": {"base64": "qr-code-value"}}
    });
    let response = c.webhook(&instance, &org, Some(&secret), qr).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["effect"], "state");
    let after_qr = c
        .store
        .get_integration(c.org, c.agent, c.integration)
        .expect("reads the integration");
    assert_eq!(after_qr.connection_state, "awaiting_scan");

    let open = c
        .webhook(&instance, &org, Some(&secret), state_event("open"))
        .await;
    assert_eq!(open.status, StatusCode::OK, "{}", open.raw);
    let after_open = c
        .store
        .get_integration(c.org, c.agent, c.integration)
        .expect("reads the integration");
    assert_eq!(after_open.connection_state, "connected");
}

#[tokio::test(flavor = "multi_thread")]
async fn archived_and_unknown_database_instances_give_404() {
    let c = DbScenario::new("archived", Some("http://harness.test")).await;
    let archived: IntegrationId = c
        .store
        .create_integration(c.org, c.agent, "whatsapp".to_owned(), "archived".to_owned())
        .expect("creates the archived integration")
        .id
        .parse()
        .expect("archived integration id");
    let archived_instance = format!("poph-{}", archived.to_string().replace('-', ""));
    let archived_secret = c.cipher.webhook_secret(c.org, archived).expose().clone();
    let response = c
        .webhook(
            &archived_instance,
            &c.org.to_string(),
            Some(&archived_secret),
            text_event("MSG-DB-4", "oi"),
        )
        .await;
    assert_eq!(response.status, StatusCode::NOT_FOUND, "{}", response.raw);

    let unknown = c
        .webhook(
            "poph-does-not-exist",
            &c.org.to_string(),
            Some(&c.derived_secret()),
            text_event("MSG-DB-5", "oi"),
        )
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND, "{}", unknown.raw);
    assert_eq!(c.pending_count(), 0, "nothing recorded");
}

#[tokio::test(flavor = "multi_thread")]
async fn register_webhook_posts_callback_with_derived_secret_to_fake_evolution() {
    let c = DbScenario::new("register", Some("http://harness.test")).await;
    for _ in 0..200 {
        if !c.captured.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    c.captured.lock().unwrap().clear();
    let resolver = c.state.whatsapp_resolver();
    let channel = resolver
        .by_integration(c.org, c.integration)
        .expect("database channel resolves");
    assert_eq!(channel.instance, c.derived_instance());
    let result = register_webhook(&resolver, &channel).await;
    assert!(matches!(result, Ok(Registration::Registered)));

    let calls = c.captured.lock().unwrap();
    assert_eq!(calls.len(), 1, "one set webhook call: {calls:?}");
    let (instance, _http_secret_header, body) = &calls[0];
    assert_eq!(instance, &c.derived_instance());
    assert_eq!(
        body["webhook"]["url"],
        format!(
            "http://harness.test/webhook/evolution/{}/{}",
            c.org,
            c.derived_instance()
        )
    );
    assert_eq!(
        body["webhook"]["headers"][SECRET_HEADER],
        c.derived_secret()
    );
    let events: Vec<&str> = body["webhook"]["events"]
        .as_array()
        .expect("events array")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(
        events,
        vec!["MESSAGES_UPSERT", "CONNECTION_UPDATE", "QRCODE_UPDATED"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn register_webhook_without_base_url_is_not_configured_and_does_not_call() {
    let c = DbScenario::new("register-none", None).await;
    let resolver = c.state.whatsapp_resolver();
    let channel = resolver
        .by_integration(c.org, c.integration)
        .expect("database channel resolves");
    let result = register_webhook(&resolver, &channel).await;
    assert!(matches!(result, Ok(Registration::NotConfigured)));
    assert!(
        c.captured.lock().unwrap().is_empty(),
        "the fake Evolution was not called"
    );
}

fn failing_channel(c: &DbScenario) -> EvolutionChannel {
    let client = EvolutionClient::new(
        ConfigEvolution::new(
            c.evolution_url.clone(),
            "fail-instance",
            Secret::new(EVOLUTION_KEY.to_owned()),
        )
        .expect("fake Evolution configuration"),
    )
    .expect("fake Evolution client");
    EvolutionChannel {
        org: c.org,
        instance: "fail-instance".to_owned(),
        integration: IntegrationId::generate(),
        secret: Some(Secret::new(WEBHOOK_SECRET.to_owned())),
        client: Some(client),
        attachment_limit: ATTACHMENT_CAP,
    }
}

fn manual_resolver(c: &DbScenario, declared: Vec<EvolutionChannel>) -> WhatsAppResolver {
    let runtime = EvolutionRuntime::new(
        c.evolution_url.clone(),
        Secret::new(EVOLUTION_KEY.to_owned()),
    )
    .expect("Evolution runtime");
    WhatsAppResolver::new(
        Arc::clone(&c.store),
        declared,
        Some(Arc::new(runtime)),
        Some(Arc::new(c.cipher.clone())),
        Some("http://harness.test".to_owned()),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn malformed_legacy_row_does_not_disable_database_resolution() {
    let c = DbScenario::new("legacy-row", Some("http://harness.test")).await;
    rusqlite::Connection::open(c.store.harness_path())
        .expect("opens the database to seed the legacy row")
        .execute(
            "INSERT INTO integrations (id, org_id, agent_id, kind, status, config_json, secrets_enc, created_at, updated_at) SELECT 'legacy-fake-id', org_id, agent_id, kind, status, config_json, NULL, created_at, updated_at FROM integrations WHERE id = ?1",
            [c.integration.to_string()],
        )
        .expect("seeds the malformed legacy row");

    let rows = c
        .store
        .list_whatsapp_integrations()
        .expect("listing tolerates the malformed row");
    assert_eq!(rows.len(), 1, "only the valid row is listed");
    assert_eq!(rows[0].id, c.integration);

    let instance = c.derived_instance();
    let secret = c.derived_secret();
    let response = c
        .webhook(
            &instance,
            &c.org.to_string(),
            Some(&secret),
            text_event("MSG-DB-LEGACY-1", "Hi despite the legacy row"),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(c.pending_count(), 1, "the valid channel still receives");
}

#[tokio::test(flavor = "multi_thread")]
async fn declared_channel_for_archived_integration_gives_404() {
    let c =
        DbScenario::new_with_archived_declared("archived-declared", Some("http://harness.test"))
            .await;
    assert!(c.archived_integration.is_some());
    let org = c.org.to_string();
    let message = c
        .webhook(
            "archived-loja",
            &org,
            Some(WEBHOOK_SECRET),
            text_event("MSG-DB-ARCH-1", "oi"),
        )
        .await;
    assert_eq!(message.status, StatusCode::NOT_FOUND, "{}", message.raw);
    let wrong_secret = c
        .webhook(
            "archived-loja",
            &org,
            Some("wrong-secret"),
            text_event("MSG-DB-ARCH-2", "oi"),
        )
        .await;
    assert_eq!(
        wrong_secret.status,
        StatusCode::NOT_FOUND,
        "an archived declared channel leaks no existence through 401: {}",
        wrong_secret.raw
    );
    let state = c
        .webhook(
            "archived-loja",
            &org,
            Some(WEBHOOK_SECRET),
            state_event("open"),
        )
        .await;
    assert_eq!(state.status, StatusCode::NOT_FOUND, "{}", state.raw);
    assert_eq!(c.pending_count(), 0, "nothing recorded");
}

#[tokio::test(flavor = "multi_thread")]
async fn all_emits_one_channel_per_integration_when_names_conflict() {
    let c = DbScenario::new("all-conflict", Some("http://harness.test")).await;
    let current = c
        .store
        .get_integration(c.org, c.agent, c.integration)
        .expect("reads the integration");
    c.store
        .update_integration(
            c.org,
            c.agent,
            c.integration,
            IntegrationChange {
                version: current.version,
                status: None,
                state: None,
                configuration: Some(&json!({"evolution_instance_name": "configured-a"})),
                secrets: None,
            },
        )
        .expect("sets the configured instance name");

    let declared = EvolutionChannel {
        org: c.org,
        instance: "declared-b".to_owned(),
        integration: c.integration,
        secret: Some(Secret::new(WEBHOOK_SECRET.to_owned())),
        client: None,
        attachment_limit: ATTACHMENT_CAP,
    };
    let resolver = manual_resolver(&c, vec![declared]);
    let channels = resolver.all();
    let for_integration: Vec<&EvolutionChannel> = channels
        .iter()
        .filter(|channel| channel.org == c.org && channel.integration == c.integration)
        .collect();
    assert_eq!(
        for_integration.len(),
        1,
        "one channel per integration: {channels:?}"
    );
    let by_integration = resolver
        .by_integration(c.org, c.integration)
        .expect("channel by integration");
    assert_eq!(for_integration[0].instance, by_integration.instance);
    assert_eq!(
        channels.len(),
        1,
        "no second channel for the same integration"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn database_channel_without_cipher_key_fails_closed_with_401() {
    let c = DbScenario::new_without_cipher("no-cipher", Some("http://harness.test")).await;
    let instance = c.derived_instance();
    let resolved = c
        .state
        .whatsapp_resolver()
        .by_instance(&c.org.to_string(), &instance)
        .expect("database channel resolves without a cipher key");
    assert!(resolved.secret.is_none(), "no cipher key means no secret");

    let secret = c.derived_secret();
    let signed = c
        .webhook(
            &instance,
            &c.org.to_string(),
            Some(&secret),
            text_event("MSG-DB-NOCIPHER-1", "oi"),
        )
        .await;
    assert_eq!(signed.status, StatusCode::UNAUTHORIZED, "{}", signed.raw);
    let missing = c
        .webhook(
            &instance,
            &c.org.to_string(),
            None,
            text_event("MSG-DB-NOCIPHER-2", "oi"),
        )
        .await;
    assert_eq!(missing.status, StatusCode::UNAUTHORIZED, "{}", missing.raw);
    assert_eq!(c.pending_count(), 0, "nothing recorded");
}

#[tokio::test(flavor = "multi_thread")]
async fn same_instance_name_resolves_per_org_and_other_org_path_gives_404() {
    let c = DbScenario::new("cross-org", Some("http://harness.test")).await;
    let current = c
        .store
        .get_integration(c.org, c.agent, c.integration)
        .expect("reads the integration");
    c.store
        .update_integration(
            c.org,
            c.agent,
            c.integration,
            IntegrationChange {
                version: current.version,
                status: None,
                state: None,
                configuration: Some(&json!({"evolution_instance_name": "shared-instance"})),
                secrets: None,
            },
        )
        .expect("sets the shared instance name");

    let org2 = c
        .store
        .orgs()
        .create(NewOrg {
            name: "Other Store".to_owned(),
            slug: "other-store".to_owned(),
            config_json: String::new(),
        })
        .expect("creates the second org")
        .id;
    let agent2 = c
        .store
        .agents()
        .create(
            org2,
            NewAgent {
                name: "Other Attendant".to_owned(),
                slug: "attendant-other".to_owned(),
                ..Default::default()
            },
        )
        .expect("creates the second agent")
        .id;
    let integration2: IntegrationId = c
        .store
        .create_integration_with_config(
            org2,
            agent2,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({"evolution_instance_name": "shared-instance"}),
            None,
        )
        .expect("creates the second integration")
        .id
        .parse()
        .expect("second integration id");
    let secret1 = c.derived_secret();
    let secret2 = c.cipher.webhook_secret(org2, integration2).expose().clone();

    let first = c
        .webhook(
            "shared-instance",
            &c.org.to_string(),
            Some(&secret1),
            text_event("MSG-XO-1", "first org"),
        )
        .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.raw);
    let second = c
        .webhook(
            "shared-instance",
            &org2.to_string(),
            Some(&secret2),
            text_event("MSG-XO-2", "second org"),
        )
        .await;
    assert_eq!(second.status, StatusCode::OK, "{}", second.raw);
    assert_eq!(c.pending_count(), 1, "one pending in the first org");
    assert_eq!(
        c.store
            .inbox()
            .count_pending(org2)
            .expect("second org inbox"),
        1,
        "one pending in the second org"
    );

    let swapped = c
        .webhook(
            "shared-instance",
            &c.org.to_string(),
            Some(&secret2),
            text_event("MSG-XO-3", "swapped secret"),
        )
        .await;
    assert_eq!(swapped.status, StatusCode::UNAUTHORIZED, "{}", swapped.raw);

    let derived2 = format!("poph-{}", integration2.to_string().replace('-', ""));
    let other_org_path = c
        .webhook(
            &derived2,
            &c.org.to_string(),
            Some(&secret2),
            text_event("MSG-XO-4", "wrong org path"),
        )
        .await;
    assert_eq!(
        other_org_path.status,
        StatusCode::NOT_FOUND,
        "{}",
        other_org_path.raw
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn reconcile_webhooks_counts_and_continues_after_a_failure() {
    let c = DbScenario::new("reconcile", Some("http://harness.test")).await;
    let resolver = manual_resolver(&c, vec![failing_channel(&c)]);
    let summary = reconcile_webhooks(&resolver).await;
    assert_eq!(summary.registered, 1, "the database channel registers");
    assert_eq!(summary.failed, 1, "the failing channel is counted");
    assert_eq!(summary.not_configured, 0);
    let calls = c.captured.lock().unwrap();
    assert!(
        calls
            .iter()
            .any(|(instance, _, _)| instance == &c.derived_instance()),
        "registration continued to the good channel after the failure: {calls:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn register_webhook_propagates_fake_500_as_error() {
    let c = DbScenario::new("register-500", Some("http://harness.test")).await;
    let bad = failing_channel(&c);
    let resolver = manual_resolver(&c, Vec::new());
    let result = register_webhook(&resolver, &bad).await;
    assert!(result.is_err(), "a fake 500 is an error, not NotConfigured");
}

async fn start_fake_evolution_with_owner(instance: String, owner_jid: &'static str) -> String {
    async fn instances(State((name, owner)): State<(String, &'static str)>) -> Json<Value> {
        Json(json!([{ "name": name, "ownerJid": owner }]))
    }
    async fn connection_state(Path(instance): Path<String>) -> Json<Value> {
        Json(json!({"instance": {"instanceName": instance, "state": "open"}}))
    }
    let router = Router::new()
        .route("/instance/fetchInstances", get(instances))
        .route(
            "/instance/connectionState/{instance}",
            get(connection_state),
        )
        .with_state((instance, owner_jid));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port of the owner fake");
    let address = listener.local_addr().expect("address of the owner fake");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    format!("http://{address}")
}

#[tokio::test(flavor = "multi_thread")]
async fn connected_number_is_mirrored_into_the_integration_without_bumping_version() {
    let c = DbScenario::new("owner-phone", Some("http://harness.test")).await;
    let before = c
        .store
        .get_integration(c.org, c.agent, c.integration)
        .expect("reads the integration before the mirror");

    let evolution_url =
        start_fake_evolution_with_owner(c.derived_instance(), "5521973900086@s.whatsapp.net").await;
    let runtime = EvolutionRuntime::new(evolution_url, Secret::new(EVOLUTION_KEY.to_owned()))
        .expect("Evolution runtime");
    let resolver = WhatsAppResolver::new(
        Arc::clone(&c.store),
        Vec::new(),
        Some(Arc::new(runtime)),
        Some(Arc::new(c.cipher.clone())),
        Some("http://harness.test".to_owned()),
    );
    let channel = resolver
        .by_integration(c.org, c.integration)
        .expect("the database channel");

    assert!(
        poph_server::evolution::sync_owner_phone(&resolver, &channel).await,
        "the first mirror stores the number"
    );
    let after = c
        .store
        .get_integration(c.org, c.agent, c.integration)
        .expect("reads the integration after the mirror");
    assert_eq!(after.configuration["phone"], "5521973900086");
    assert_eq!(
        after.version, before.version,
        "the mirror does not invalidate an edit the operator already has open"
    );
    assert!(
        !poph_server::evolution::sync_owner_phone(&resolver, &channel).await,
        "mirroring the same number again changes nothing"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn reconnect_with_a_holders_number_keeps_the_holder_unchanged() {
    let c = DbScenario::new("reconnect-holder", Some("http://harness.test")).await;
    let phone = "5511900000020";
    let holder = c.integration;
    let holder_instance = c.derived_instance();
    let holder_secret = c.derived_secret();
    assert_eq!(
        c.store
            .connect_integration_with_phone(c.org, holder, phone)
            .expect("connects the holder"),
        poph_store::ClaimOutcome::Claimed { changed: true }
    );
    let holder_before = c
        .store
        .get_integration(c.org, c.agent, holder)
        .expect("reads the holder");
    assert_eq!(holder_before.connection_state, "connected");

    let contender = c
        .store
        .create_integration_with_config(
            c.org,
            c.agent,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({"phone": phone, "instance": "contender"}),
            None,
        )
        .expect("creates the contender");
    let contender_id: IntegrationId = contender.id.parse().expect("contender id");
    assert_eq!(contender.connection_state, "disconnected");
    let contender_instance = format!("poph-{}", contender_id.to_string().replace('-', ""));
    let contender_secret = c
        .cipher
        .webhook_secret(c.org, contender_id)
        .expose()
        .clone();
    {
        let mut owners = c.owners.lock().unwrap();
        owners.insert(holder_instance.clone(), phone.to_owned());
        owners.insert(contender_instance.clone(), phone.to_owned());
    }
    let connected_sql = format!(
        "SELECT COUNT(*) FROM integrations WHERE connection_state = 'connected' AND json_extract(config_json, '$.phone') = '{phone}'"
    );
    let connected_holders = || -> i64 {
        rusqlite::Connection::open(c.store.harness_path())
            .expect("opens the database to check")
            .query_row(&connected_sql, [], |row| row.get(0))
            .expect("counts connected holders")
    };
    assert_eq!(connected_holders(), 1);

    let contender_open = c
        .webhook(
            &contender_instance,
            &c.org.to_string(),
            Some(&contender_secret),
            state_event("open"),
        )
        .await;
    assert_eq!(
        contender_open.status,
        StatusCode::OK,
        "{}",
        contender_open.raw
    );
    assert_eq!(contender_open.body["effect"], "state");
    let contender_after = c
        .store
        .get_integration(c.org, c.agent, contender_id)
        .expect("reads the contender");
    assert_eq!(
        contender_after.connection_state, "disconnected",
        "the rejected contender does not stay connected"
    );
    assert_eq!(contender_after.configuration["phone"], phone);
    assert_eq!(contender_after.configuration["instance"], "contender");
    let rejection = contender_after
        .pairing_rejection
        .expect("the contender records the rejection");
    assert_eq!(rejection.code, "number_in_use");
    assert_eq!(rejection.phone, phone);
    assert!(rejection.at > 0);
    let holder_after = c
        .store
        .get_integration(c.org, c.agent, holder)
        .expect("reads the holder");
    assert_eq!(holder_after.connection_state, "connected");
    assert_eq!(holder_after.configuration, holder_before.configuration);
    assert_eq!(holder_after.version, holder_before.version);
    assert!(holder_after.pairing_rejection.is_none());
    assert_eq!(connected_holders(), 1);

    let holder_open = c
        .webhook(
            &holder_instance,
            &c.org.to_string(),
            Some(&holder_secret),
            state_event("open"),
        )
        .await;
    assert_eq!(holder_open.status, StatusCode::OK, "{}", holder_open.raw);
    assert_eq!(holder_open.body["effect"], "state");
    let holder_replayed = c
        .store
        .get_integration(c.org, c.agent, holder)
        .expect("reads the holder after replay");
    assert_eq!(holder_replayed.connection_state, "connected");
    assert_eq!(holder_replayed.configuration, holder_before.configuration);
    assert_eq!(holder_replayed.version, holder_before.version);
    assert!(holder_replayed.pairing_rejection.is_none());
    assert_eq!(connected_holders(), 1);
    let contender_final = c
        .store
        .get_integration(c.org, c.agent, contender_id)
        .expect("reads the contender after replay");
    assert_eq!(contender_final.connection_state, "disconnected");
    assert!(contender_final.pairing_rejection.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn reconnect_without_owner_uses_retained_number_and_keeps_holder_unchanged() {
    let c = DbScenario::new("reconnect-retained", Some("http://harness.test")).await;
    let phone = "5511900000022";
    let holder = c.integration;
    let holder_instance = c.derived_instance();
    let holder_secret = c.derived_secret();
    assert_eq!(
        c.store
            .connect_integration_with_phone(c.org, holder, phone)
            .expect("connects the holder"),
        poph_store::ClaimOutcome::Claimed { changed: true }
    );
    let holder_before = c
        .store
        .get_integration(c.org, c.agent, holder)
        .expect("reads the holder");
    assert_eq!(holder_before.connection_state, "connected");

    let contender = c
        .store
        .create_integration_with_config(
            c.org,
            c.agent,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({"phone": phone, "instance": "contender", "keep": "value"}),
            None,
        )
        .expect("creates the contender");
    let contender_id: IntegrationId = contender.id.parse().expect("contender id");
    assert_eq!(contender.connection_state, "disconnected");
    let contender_instance = format!("poph-{}", contender_id.to_string().replace('-', ""));
    let contender_secret = c
        .cipher
        .webhook_secret(c.org, contender_id)
        .expose()
        .clone();
    c.owners
        .lock()
        .unwrap()
        .insert(holder_instance.clone(), phone.to_owned());
    {
        let mut open = c.open_instances.lock().unwrap();
        open.insert(holder_instance.clone(), ());
        open.insert(contender_instance.clone(), ());
    }
    let connected_sql = format!(
        "SELECT COUNT(*) FROM integrations WHERE connection_state = 'connected' AND json_extract(config_json, '$.phone') = '{phone}'"
    );
    let connected_holders = || -> i64 {
        rusqlite::Connection::open(c.store.harness_path())
            .expect("opens the database to check")
            .query_row(&connected_sql, [], |row| row.get(0))
            .expect("counts connected holders")
    };

    let contender_open = c
        .webhook(
            &contender_instance,
            &c.org.to_string(),
            Some(&contender_secret),
            state_event("open"),
        )
        .await;
    assert_eq!(
        contender_open.status,
        StatusCode::OK,
        "{}",
        contender_open.raw
    );
    assert_eq!(contender_open.body["effect"], "state");
    let contender_after = c
        .store
        .get_integration(c.org, c.agent, contender_id)
        .expect("reads the contender");
    assert_eq!(contender_after.connection_state, "disconnected");
    assert_eq!(contender_after.configuration["phone"], phone);
    assert_eq!(contender_after.configuration["instance"], "contender");
    assert_eq!(contender_after.configuration["keep"], "value");
    let rejection = contender_after
        .pairing_rejection
        .expect("the contender records the rejection");
    assert_eq!(rejection.code, "number_in_use");
    assert_eq!(rejection.phone, phone);
    assert_eq!(contender_after.version, contender.version);
    let holder_after = c
        .store
        .get_integration(c.org, c.agent, holder)
        .expect("reads the holder");
    assert_eq!(holder_after.connection_state, "connected");
    assert_eq!(holder_after.configuration, holder_before.configuration);
    assert_eq!(holder_after.version, holder_before.version);
    assert!(holder_after.pairing_rejection.is_none());
    assert_eq!(connected_holders(), 1);

    let holder_open = c
        .webhook(
            &holder_instance,
            &c.org.to_string(),
            Some(&holder_secret),
            state_event("open"),
        )
        .await;
    assert_eq!(holder_open.status, StatusCode::OK, "{}", holder_open.raw);
    assert_eq!(holder_open.body["effect"], "state");
    let holder_replayed = c
        .store
        .get_integration(c.org, c.agent, holder)
        .expect("reads the holder after replay");
    assert_eq!(holder_replayed.connection_state, "connected");
    assert_eq!(holder_replayed.configuration, holder_before.configuration);
    assert_eq!(holder_replayed.version, holder_before.version);
    assert!(holder_replayed.pairing_rejection.is_none());
    assert_eq!(connected_holders(), 1);

    let summary = reconcile_webhooks(&c.state.whatsapp_resolver()).await;
    assert_eq!(summary.registered, 2);
    assert_eq!(summary.failed, 0);
    let holder_reconciled = c
        .store
        .get_integration(c.org, c.agent, holder)
        .expect("reads the holder after boot reconciliation");
    assert_eq!(holder_reconciled.connection_state, "connected");
    assert_eq!(holder_reconciled.configuration, holder_before.configuration);
    assert_eq!(holder_reconciled.version, holder_before.version);
    assert!(holder_reconciled.pairing_rejection.is_none());
    let contender_reconciled = c
        .store
        .get_integration(c.org, c.agent, contender_id)
        .expect("reads the contender after boot reconciliation");
    assert_eq!(contender_reconciled.connection_state, "disconnected");
    assert!(contender_reconciled.pairing_rejection.is_some());
    assert_eq!(connected_holders(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn delayed_open_does_not_override_close_or_claim_the_phone() {
    let c = DbScenario::new("stale-open", Some("http://harness.test")).await;
    let phone = "5511900000021";
    let integration = c.integration;
    let instance = c.derived_instance();
    let secret = c.derived_secret();
    let before = c
        .store
        .get_integration(c.org, c.agent, integration)
        .expect("reads the integration");
    let gate = Arc::new(FakeGate {
        arrived: Semaphore::new(0),
        release: Semaphore::new(0),
        hold_once: AtomicBool::new(true),
    });
    c.owners
        .lock()
        .unwrap()
        .insert(instance.clone(), phone.to_owned());
    c.gates
        .lock()
        .unwrap()
        .insert(instance.clone(), Arc::clone(&gate));
    let client = c.client.clone();
    let url = format!("{}/webhook/evolution/{}/{}", c.base, c.org, instance);
    let header_secret = secret.clone();
    let open_body = state_event("open");
    let open_task = tokio::spawn(async move {
        let response = client
            .post(url)
            .header(SECRET_HEADER, header_secret)
            .json(&open_body)
            .send()
            .await
            .expect("open webhook response");
        let status = response.status();
        let body: Value = response.json().await.expect("open webhook body");
        (status, body)
    });
    let arrived = gate
        .arrived
        .acquire()
        .await
        .expect("fetchInstances arrived");
    arrived.forget();

    let closed = c
        .webhook(
            &instance,
            &c.org.to_string(),
            Some(&secret),
            state_event("close"),
        )
        .await;
    assert_eq!(closed.status, StatusCode::OK, "{}", closed.raw);
    assert_eq!(closed.body["effect"], "state");
    gate.release.add_permits(1);

    let (open_status, open_response) = open_task.await.expect("open task");
    assert_eq!(open_status, StatusCode::OK);
    assert_eq!(open_response["effect"], "state");
    let after = c
        .store
        .get_integration(c.org, c.agent, integration)
        .expect("reads the integration");
    assert_eq!(after.connection_state, "disconnected");
    assert_eq!(after.configuration, before.configuration);
    assert_eq!(after.version, before.version);
    assert!(after.configuration.get("phone").is_none());
    assert!(after.pairing_rejection.is_none());
    assert_eq!(
        c.store.phone_holder(phone, None).expect("reads the holder"),
        None
    );

    let other = c
        .store
        .create_integration(c.org, c.agent, "whatsapp".to_owned(), "active".to_owned())
        .expect("creates another integration");
    let other_id: IntegrationId = other.id.parse().expect("other integration id");
    assert_eq!(
        c.store
            .connect_integration_with_phone(c.org, other_id, phone)
            .expect("claims the phone"),
        poph_store::ClaimOutcome::Claimed { changed: true }
    );
    let holder = c
        .store
        .phone_holder(phone, None)
        .expect("reads the holder")
        .expect("the other integration holds the phone");
    assert_eq!(holder.integration, other_id);
}

#[tokio::test(flavor = "multi_thread")]
async fn state_promotion_with_a_late_open_keeps_only_the_holder_connected() {
    let c = DbScenario::new("state-late-open", Some("http://harness.test")).await;
    let phone = "5511900000030";
    let holder = c.integration;
    let holder_instance = c.derived_instance();
    let holder_secret = c.derived_secret();
    assert_eq!(
        c.store
            .connect_integration_with_phone(c.org, holder, phone)
            .expect("connects the holder"),
        poph_store::ClaimOutcome::Claimed { changed: true }
    );
    let holder_before = c
        .store
        .get_integration(c.org, c.agent, holder)
        .expect("reads the holder");
    let contender = c
        .store
        .create_integration_with_config(
            c.org,
            c.agent,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({"phone": phone, "instance": "contender", "keep": "value"}),
            None,
        )
        .expect("creates the contender");
    let contender_id: IntegrationId = contender.id.parse().expect("contender id");
    let contender_instance = format!("poph-{}", contender_id.to_string().replace('-', ""));
    let contender_secret = c
        .cipher
        .webhook_secret(c.org, contender_id)
        .expose()
        .clone();
    let gate = Arc::new(FakeGate {
        arrived: Semaphore::new(0),
        release: Semaphore::new(0),
        hold_once: AtomicBool::new(true),
    });
    {
        let mut owners = c.owners.lock().unwrap();
        owners.insert(holder_instance.clone(), phone.to_owned());
        owners.insert(contender_instance.clone(), phone.to_owned());
    }
    {
        let mut open = c.open_instances.lock().unwrap();
        open.insert(holder_instance.clone(), ());
        open.insert(contender_instance.clone(), ());
    }
    c.gates
        .lock()
        .unwrap()
        .insert(contender_instance.clone(), Arc::clone(&gate));
    let client = c.client.clone();
    let url = format!(
        "{}/webhook/evolution/{}/{}",
        c.base, c.org, contender_instance
    );
    let open_secret = contender_secret.clone();
    let open_body = state_event("open");
    let open_task = tokio::spawn(async move {
        let response = client
            .post(url)
            .header(SECRET_HEADER, open_secret)
            .json(&open_body)
            .send()
            .await
            .expect("open webhook response");
        let status = response.status();
        let body: Value = response.json().await.expect("open webhook body");
        (status, body)
    });
    let arrived = gate
        .arrived
        .acquire()
        .await
        .expect("fetchInstances arrived");
    arrived.forget();

    let state_path = format!(
        "/admin/v1/orgs/{}/agents/{}/integrations/{}/whatsapp/state",
        c.org, c.agent, contender_id
    );
    let state = c.admin(Method::GET, &state_path, None, None).await;
    assert_eq!(state.status, StatusCode::OK, "{}", state.raw);
    assert_eq!(state.body["connection_state"], "disconnected");
    let contender_after_state = c
        .store
        .get_integration(c.org, c.agent, contender_id)
        .expect("reads the contender");
    assert_eq!(contender_after_state.connection_state, "disconnected");
    assert_eq!(contender_after_state.configuration["phone"], phone);
    assert_eq!(contender_after_state.configuration["instance"], "contender");
    assert_eq!(contender_after_state.configuration["keep"], "value");
    let rejection = contender_after_state
        .pairing_rejection
        .clone()
        .expect("the contender records the rejection");
    assert_eq!(rejection.code, "number_in_use");
    assert_eq!(rejection.phone, phone);
    assert_eq!(contender_after_state.version, contender.version);
    let holder_after_state = c
        .store
        .get_integration(c.org, c.agent, holder)
        .expect("reads the holder");
    assert_eq!(holder_after_state.connection_state, "connected");
    assert_eq!(
        holder_after_state.configuration,
        holder_before.configuration
    );
    assert_eq!(holder_after_state.version, holder_before.version);
    assert!(holder_after_state.pairing_rejection.is_none());
    let updated_before_release: i64 = rusqlite::Connection::open(c.store.harness_path())
        .expect("opens the database to check")
        .query_row(
            "SELECT updated_at FROM integrations WHERE id = ?1",
            [contender_id.to_string()],
            |row| row.get(0),
        )
        .expect("reads the contender updated_at");

    gate.release.add_permits(1);
    let (open_status, open_response) = open_task.await.expect("open task");
    assert_eq!(open_status, StatusCode::OK);
    assert_eq!(open_response["effect"], "state");
    let contender_after_stale = c
        .store
        .get_integration(c.org, c.agent, contender_id)
        .expect("reads the contender after the delayed open");
    assert_eq!(contender_after_stale.connection_state, "disconnected");
    assert_eq!(
        contender_after_stale.configuration,
        contender_after_state.configuration
    );
    assert_eq!(
        contender_after_stale.pairing_rejection,
        Some(rejection.clone())
    );
    let updated_after_release: i64 = rusqlite::Connection::open(c.store.harness_path())
        .expect("opens the database to check")
        .query_row(
            "SELECT updated_at FROM integrations WHERE id = ?1",
            [contender_id.to_string()],
            |row| row.get(0),
        )
        .expect("reads the contender updated_at");
    assert_eq!(
        updated_after_release, updated_before_release,
        "the stale open wrote nothing"
    );
    let connected_sql = format!(
        "SELECT COUNT(*) FROM integrations WHERE connection_state = 'connected' AND json_extract(config_json, '$.phone') = '{phone}'"
    );
    let connected_holders = || -> i64 {
        rusqlite::Connection::open(c.store.harness_path())
            .expect("opens the database to check")
            .query_row(&connected_sql, [], |row| row.get(0))
            .expect("counts connected holders")
    };
    assert_eq!(connected_holders(), 1);
    let holder_view = c
        .store
        .phone_holder(phone, None)
        .expect("reads the holder")
        .expect("the holder exists");
    assert_eq!(holder_view.integration, holder);
    assert_eq!(
        c.store
            .phone_holder(phone, Some(holder))
            .expect("reads the holder"),
        None
    );

    let holder_open = c
        .webhook(
            &holder_instance,
            &c.org.to_string(),
            Some(&holder_secret),
            state_event("open"),
        )
        .await;
    assert_eq!(holder_open.status, StatusCode::OK, "{}", holder_open.raw);
    assert_eq!(holder_open.body["effect"], "state");
    let holder_replayed = c
        .store
        .get_integration(c.org, c.agent, holder)
        .expect("reads the holder after replay");
    assert_eq!(holder_replayed.connection_state, "connected");
    assert_eq!(holder_replayed.configuration, holder_before.configuration);
    assert_eq!(holder_replayed.version, holder_before.version);
    assert!(holder_replayed.pairing_rejection.is_none());
    assert_eq!(connected_holders(), 1);

    let summary = reconcile_webhooks(&c.state.whatsapp_resolver()).await;
    assert_eq!(summary.registered, 2);
    assert_eq!(summary.failed, 0);
    let holder_reconciled = c
        .store
        .get_integration(c.org, c.agent, holder)
        .expect("reads the holder after reconciliation");
    assert_eq!(holder_reconciled.connection_state, "connected");
    assert_eq!(holder_reconciled.configuration, holder_before.configuration);
    assert_eq!(holder_reconciled.version, holder_before.version);
    assert!(holder_reconciled.pairing_rejection.is_none());
    let contender_reconciled = c
        .store
        .get_integration(c.org, c.agent, contender_id)
        .expect("reads the contender after reconciliation");
    assert_eq!(contender_reconciled.connection_state, "disconnected");
    assert!(contender_reconciled.pairing_rejection.is_some());
    assert_eq!(connected_holders(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn state_promotion_connects_a_free_phone() {
    let c = DbScenario::new("state-free", Some("http://harness.test")).await;
    let phone = "5511900000031";
    let integration = c.integration;
    let instance = c.derived_instance();
    let before = c
        .store
        .get_integration(c.org, c.agent, integration)
        .expect("reads the integration");
    c.owners
        .lock()
        .unwrap()
        .insert(instance.clone(), phone.to_owned());
    c.open_instances.lock().unwrap().insert(instance, ());
    let path = format!(
        "/admin/v1/orgs/{}/agents/{}/integrations/{}/whatsapp/state",
        c.org, c.agent, integration
    );
    let response = c.admin(Method::GET, &path, None, None).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["state"], "open");
    assert_eq!(response.body["connection_state"], "connected");
    assert_eq!(response.body["phone"], phone);
    let after = c
        .store
        .get_integration(c.org, c.agent, integration)
        .expect("reads the integration");
    assert_eq!(after.connection_state, "connected");
    assert_eq!(after.configuration["phone"], phone);
    assert_eq!(after.version, before.version);
    assert!(after.pairing_rejection.is_none());
    let holder = c
        .store
        .phone_holder(phone, None)
        .expect("reads the holder")
        .expect("the integration holds the phone");
    assert_eq!(holder.integration, integration);
}

#[tokio::test(flavor = "multi_thread")]
async fn qrcode_open_branch_connects_a_free_phone() {
    let c = DbScenario::new("qrcode-free", Some("http://harness.test")).await;
    let phone = "5511900000032";
    let integration = c.integration;
    let instance = c.derived_instance();
    let before = c
        .store
        .get_integration(c.org, c.agent, integration)
        .expect("reads the integration");
    c.owners
        .lock()
        .unwrap()
        .insert(instance.clone(), phone.to_owned());
    c.open_instances.lock().unwrap().insert(instance, ());
    let path = format!(
        "/admin/v1/orgs/{}/agents/{}/integrations/{}/whatsapp/qrcode",
        c.org, c.agent, integration
    );
    let response = c
        .admin(Method::POST, &path, None, Some(before.version))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["state"], "open");
    assert_eq!(response.body["connection_state"], "connected");
    assert_eq!(response.body["qrcode"], Value::Null);
    assert_eq!(response.body["phone"], phone);
    let after = c
        .store
        .get_integration(c.org, c.agent, integration)
        .expect("reads the integration");
    assert_eq!(after.connection_state, "connected");
    assert_eq!(after.configuration["phone"], phone);
    assert_eq!(after.version, before.version);
    assert!(after.pairing_rejection.is_none());
    let holder = c
        .store
        .phone_holder(phone, None)
        .expect("reads the holder")
        .expect("the integration holds the phone");
    assert_eq!(holder.integration, integration);
}

#[tokio::test(flavor = "multi_thread")]
async fn qrcode_open_branch_does_not_promote_a_held_phone() {
    let c = DbScenario::new("qrcode-held", Some("http://harness.test")).await;
    let phone = "5511900000033";
    let holder = c.integration;
    let holder_instance = c.derived_instance();
    assert_eq!(
        c.store
            .connect_integration_with_phone(c.org, holder, phone)
            .expect("connects the holder"),
        poph_store::ClaimOutcome::Claimed { changed: true }
    );
    let holder_before = c
        .store
        .get_integration(c.org, c.agent, holder)
        .expect("reads the holder");
    let contender = c
        .store
        .create_integration_with_config(
            c.org,
            c.agent,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({"instance": "contender"}),
            None,
        )
        .expect("creates the contender");
    let contender_id: IntegrationId = contender.id.parse().expect("contender id");
    let contender_instance = format!("poph-{}", contender_id.to_string().replace('-', ""));
    {
        let mut owners = c.owners.lock().unwrap();
        owners.insert(holder_instance, phone.to_owned());
        owners.insert(contender_instance.clone(), phone.to_owned());
    }
    c.open_instances
        .lock()
        .unwrap()
        .insert(contender_instance, ());
    let path = format!(
        "/admin/v1/orgs/{}/agents/{}/integrations/{}/whatsapp/qrcode",
        c.org, c.agent, contender_id
    );
    let response = c
        .admin(Method::POST, &path, None, Some(contender.version))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["state"], "open");
    assert_eq!(response.body["connection_state"], "disconnected");
    let contender_after = c
        .store
        .get_integration(c.org, c.agent, contender_id)
        .expect("reads the contender");
    assert_eq!(contender_after.connection_state, "disconnected");
    assert_eq!(contender_after.version, contender.version);
    let rejection = contender_after
        .pairing_rejection
        .expect("the contender records the rejection");
    assert_eq!(rejection.code, "number_in_use");
    assert_eq!(rejection.phone, phone);
    let holder_after = c
        .store
        .get_integration(c.org, c.agent, holder)
        .expect("reads the holder");
    assert_eq!(holder_after.connection_state, "connected");
    assert_eq!(holder_after.configuration, holder_before.configuration);
    assert_eq!(holder_after.version, holder_before.version);
    assert!(holder_after.pairing_rejection.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn inbound_message_triggers_avatar_refresh_for_contact() {
    let c = Scenario::new("avatar-contact-trigger").await;
    c.store
        .connect_integration_with_phone(c.org, c.integration, "5511900000098")
        .expect("connects the integration");
    let peer = "5511000000000";
    let mut body = text_event("MSG-AVA-TRIGGER-1", "hello");
    body["data"]["key"]["remoteJid"] = json!(format!("{peer}@s.whatsapp.net"));
    let response = c.deliver(body).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let sql = format!(
        "SELECT COUNT(*) FROM contact_avatars WHERE kind = 'contact' AND identity_key = '{peer}'"
    );
    for _ in 0..200 {
        if c.count(&sql) == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(c.count(&sql), 1, "contact avatar request was not triggered");
    let row = c.one_row(
        "SELECT kind, identity_key FROM contact_avatars WHERE kind = 'contact' AND identity_key = ?1",
        peer,
    );
    assert_eq!(row[0].as_deref(), Some("contact"));
    assert_eq!(row[1].as_deref(), Some(peer));
}

#[tokio::test(flavor = "multi_thread")]
async fn device_message_triggers_avatar_refresh_for_contact_and_account() {
    let c = Scenario::new("avatar-device-trigger").await;
    c.enable_matrix();
    let phone = "5511000000001";
    c.store
        .connect_integration_with_phone(c.org, c.integration, phone)
        .expect("connects the integration");
    let mut body = device_event("MSG-AVA-TRIGGER-DEV", "typed on device");
    body["data"]["key"]["remoteJid"] = json!(format!("{phone}@s.whatsapp.net"));
    let response = c.deliver(body).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["effect"], "device");
    let contact_sql = format!(
        "SELECT COUNT(*) FROM contact_avatars WHERE kind = 'contact' AND identity_key = '{phone}'"
    );
    let account_sql = format!(
        "SELECT COUNT(*) FROM contact_avatars WHERE kind = 'account' AND identity_key = '{phone}'"
    );
    for _ in 0..200 {
        if c.count(&contact_sql) == 1 && c.count(&account_sql) == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(c.count(&contact_sql), 1, "contact request not triggered");
    assert_eq!(c.count(&account_sql), 1, "account request not triggered");
}

#[tokio::test(flavor = "multi_thread")]
async fn webhook_on_no_assistant_channel_lands_in_queue_without_turn_or_outbox() {
    let c = Scenario::new_without_assistant("no-assistant").await;
    let integration = c
        .no_assistant_integration
        .expect("the channel without assistant");
    let anchor = c.anchor.expect("the anchor");
    let department = c.department.expect("the department");
    let mut body = text_event("MSG-NO-ASSIST-1", "hello without assistant");
    body["instance"] = json!("without-assistant");
    body["destination"] = json!("http://harness.test/webhook/evolution/x/without-assistant");
    let response = c
        .webhook(
            "without-assistant",
            &c.org.to_string(),
            Some(WEBHOOK_SECRET),
            body,
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["situation"], "new");
    no_client_data(&response);
    assert_eq!(
        c.pending_count(),
        0,
        "the inbox row is inserted already processed"
    );
    let conversations = c.conversations();
    assert_eq!(conversations.len(), 1);
    let conversation = &conversations[0];
    assert_eq!(
        conversation.status,
        poph_store::ConversationStatus::Transferred
    );
    assert_eq!(conversation.agent_id, anchor);
    assert_eq!(conversation.integration_id, Some(integration));
    assert_eq!(conversation.target_department, Some(department));
    assert_eq!(conversation.external_peer.as_deref(), Some(PHONE));
    let assignment = c
        .store
        .conversations()
        .assignments(c.org, &[conversation.id])
        .expect("reads the assignment")
        .remove(&conversation.id)
        .expect("the conversation has an assignment row");
    assert_eq!(assignment.assignee_id, None);
    assert_eq!(assignment.assigned_at, None);
    let inbox_entry = c.one_row(
        "SELECT processed_at FROM inbox WHERE external_message_id = ?1",
        "MSG-NO-ASSIST-1",
    );
    assert!(
        inbox_entry[0].is_some(),
        "the inbox row is processed on insert"
    );
    assert_eq!(c.count("SELECT COUNT(*) FROM turns"), 0);
    assert_eq!(c.count("SELECT COUNT(*) FROM outbox"), 0);
    assert_eq!(
        c.store
            .messages()
            .count_rows(c.org, conversation.id)
            .expect("counts messages"),
        1
    );
    let filter = FilterConversations {
        queue: true,
        department: Some(department),
        ..FilterConversations::default()
    };
    let waiting = c
        .store
        .conversations()
        .list_filter(c.org, &filter, Page::with_limit(50))
        .expect("lists the queue");
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].id, conversation.id);
    assert_eq!(
        c.count("SELECT COUNT(*) FROM org_events WHERE kind = 'message.created'"),
        1
    );
    assert_eq!(
        c.count("SELECT COUNT(*) FROM org_events WHERE kind = 'conversation.updated'"),
        1
    );
}
