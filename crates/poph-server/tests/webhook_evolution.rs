use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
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
    ConversationStatus, FilterConversations, IntegrationChange, IntegrationOwner, NewAgent,
    NewConversation, NewDepartment, NewOrg, Page, Store,
};
use poph_types::config::{EvolutionConfig, EvolutionInstanceConfig};
use poph_types::{
    AgentId, ConversationId, DepartmentId, HarnessConfig, IntegrationId, MessageId, OrgId, Secret,
};
use rand_core::OsRng;
use reqwest::Client;
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tracing_subscriber::fmt::MakeWriter;

const WEBHOOK_SECRET: &str = "segredo-webhook-teste-hr26b";
const EVOLUTION_KEY: &str = "chave-evo-teste-123";
const PHONE: &str = "5511999990000";
const MEMBER_ACTOR: &str = "user:alice";
const PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("argon2 hash")
        .to_string()
}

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

type GateSignal = Arc<tokio::sync::Notify>;
type DownloadGate = Arc<Mutex<Option<(String, GateSignal, GateSignal)>>>;

#[derive(Clone)]
struct FakeEvolution {
    downloads: Arc<AtomicUsize>,
    retry_calls: Arc<AtomicUsize>,
    download_gate: DownloadGate,
}

fn take_download_gate(
    gate: &Mutex<Option<(String, GateSignal, GateSignal)>>,
    message_id: &str,
) -> Option<(GateSignal, GateSignal)> {
    let mut guard = gate.lock().expect("download gate");
    match guard.as_ref() {
        Some((expected, _, _)) if expected == message_id => {
            guard.take().map(|(_, entered, release)| (entered, release))
        }
        _ => None,
    }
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
    let message_id = body["message"]["key"]["id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let response = match message_id.as_str() {
        "MSG-IMG-1" | "MSG-DELAY-1" | "MSG-DEV-IMG-1" => (
            StatusCode::OK,
            Json(json!({"base64": PNG_B64, "mimetype": "image/png"})),
        ),
        "MSG-ZIP-1" => (
            StatusCode::OK,
            Json(
                json!({"base64": "UEsDBGZha2UtemlwLWNvbnRlbnQ=", "mimetype": "application/zip", "fileName": "package.zip"}),
            ),
        ),
        "MSG-DEV-AUDIO-1" => (
            StatusCode::OK,
            Json(json!({"base64": "T2dnUw==", "mimetype": "audio/ogg"})),
        ),
        "MSG-DEV-DOC-1" => (
            StatusCode::OK,
            Json(
                json!({"base64": "JVBERi0xLjQKMSAwIG9iago8PD4+CmVuZG9iagp0cmFpbGVyCjw8Pj4KJSVFT0YK", "mimetype": "application/pdf"}),
            ),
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
    };
    if let Some((entered, release)) = take_download_gate(&evo.download_gate, &message_id) {
        entered.notify_one();
        release.notified().await;
    }
    response
}

async fn start_fake_evolution() -> (String, Arc<AtomicUsize>, DownloadGate) {
    let downloads = Arc::new(AtomicUsize::new(0));
    let download_gate: DownloadGate = Arc::new(Mutex::new(None));
    let router = Router::new()
        .route(
            "/chat/getBase64FromMediaMessage/{instance}",
            post(download_fake_media),
        )
        .with_state(FakeEvolution {
            downloads: Arc::clone(&downloads),
            retry_calls: Arc::new(AtomicUsize::new(0)),
            download_gate: Arc::clone(&download_gate),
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
    (format!("http://{address}"), downloads, download_gate)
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
    member_integration: Option<IntegrationId>,
    department: Option<DepartmentId>,
    downloads: Arc<AtomicUsize>,
    download_gate: DownloadGate,
    disable: Option<oneshot::Sender<()>>,
}

struct Response {
    status: StatusCode,
    body: Value,
    raw: String,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        Self::build(label, false, false).await
    }

    async fn new_without_assistant(label: &str) -> Self {
        Self::build(label, true, false).await
    }

    async fn new_with_member(label: &str) -> Self {
        Self::build(label, false, true).await
    }

    async fn build(label: &str, with_no_assistant: bool, with_member: bool) -> Self {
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
        let (mut anchor, mut no_assistant_integration, mut department, mut member_integration) =
            (None, None, None, None);
        if with_no_assistant {
            let created_department = store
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
                    IntegrationOwner::None,
                    "whatsapp".to_owned(),
                    "active".to_owned(),
                    json!({ "department_id": created_department.to_string() }),
                    None,
                )
                .expect("creates the channel without an assistant");
            let integration: IntegrationId =
                channel.id.parse().expect("no assistant integration id");
            anchor = Some(channel.agent_id);
            no_assistant_integration = Some(integration);
            department = Some(created_department);
        }
        if with_member {
            let channel = store
                .create_org_integration(
                    org,
                    IntegrationOwner::Member(MEMBER_ACTOR.to_owned()),
                    "whatsapp".to_owned(),
                    "active".to_owned(),
                    json!({}),
                    None,
                )
                .expect("creates the member-owned channel");
            anchor = Some(channel.agent_id);
            member_integration = Some(channel.id.parse().expect("member integration id"));
        }

        let (url_evo, downloads, download_gate) = start_fake_evolution().await;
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
        if let Some(integration) = member_integration {
            channels.push(EvolutionChannel {
                org,
                instance: "member-line".to_owned(),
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
            member_integration,
            department,
            downloads,
            download_gate,
            disable: Some(disable),
        };
        scenario.wait_until_up().await;
        scenario
    }

    fn block_next_download(&self, message_id: &str) -> (GateSignal, GateSignal) {
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        *self.download_gate.lock().expect("download gate") = Some((
            message_id.to_owned(),
            Arc::clone(&entered),
            Arc::clone(&release),
        ));
        (entered, release)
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

    async fn admin(
        &self,
        method: reqwest::Method,
        path: &str,
        token: &str,
        if_match: Option<u64>,
    ) -> Response {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(token);
        if let Some(version) = if_match {
            request = request.header("If-Match", version.to_string());
        }
        let response = request.send().await.expect("admin request");
        let status = response.status();
        let raw = response.text().await.unwrap_or_default();
        let body = serde_json::from_str(&raw).unwrap_or(Value::Null);
        Response { status, body, raw }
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

    fn attachments(&self, message: MessageId) -> Vec<poph_store::AttachmentRecord> {
        self.store
            .messages()
            .attachments(self.org, message)
            .expect("lists attachments")
    }

    async fn wait_attachments(
        &self,
        message: MessageId,
        expected: impl Fn(&[poph_store::AttachmentRecord]) -> bool,
    ) -> Vec<poph_store::AttachmentRecord> {
        for _ in 0..500 {
            let attachments = self.attachments(message);
            if expected(&attachments) {
                return attachments;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!(
            "attachments did not reach the expected state: {:?}",
            self.attachments(message)
        );
    }

    async fn wait_ready(&self, message: MessageId) -> poph_store::AttachmentRecord {
        let attachments = self
            .wait_attachments(message, |items| {
                items.len() == 1 && items[0].media_state == "ready"
            })
            .await;
        attachments[0].clone()
    }

    async fn wait_failed(&self, message: MessageId, reason: &str) -> poph_store::AttachmentRecord {
        let attachments = self
            .wait_attachments(message, |items| {
                items.len() == 1
                    && items[0].media_state == "failed"
                    && items[0].media_reason.as_deref() == Some(reason)
            })
            .await;
        attachments[0].clone()
    }

    async fn wait_downloads(&self, minimum: usize) {
        for _ in 0..500 {
            if self.downloads.load(Ordering::SeqCst) >= minimum {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!(
            "download calls stayed at {}; expected at least {minimum}",
            self.downloads.load(Ordering::SeqCst)
        );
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
    state_event_for("loja", state)
}

fn state_event_for(instance: &str, state: &str) -> Value {
    json!({
        "event": "connection.update",
        "instance": instance,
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
    let (entered, release) = c.block_next_download("MSG-IMG-1");
    let first = c.deliver(image_event("MSG-IMG-1", "product photo")).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.raw);
    let message = Scenario::message_id(&first);
    let initial = c.attachments(message);
    assert_eq!(initial.len(), 1);
    assert_eq!(initial[0].media_state, "pending");
    entered.notified().await;
    release.notify_one();
    c.wait_downloads(1).await;

    let attachments = c.wait_ready(message).await;
    assert_eq!(attachments.mime, "image/png");
    assert_eq!(attachments.extraction_status, "pending");
    assert!(attachments.size_bytes > 0);
    assert!(
        attachments.stored_at.is_some(),
        "the local copy is the store on the disk backend"
    );

    let blob = c
        .folder
        .join("dados")
        .join("blobs")
        .join(&attachments.blob_path);
    assert!(blob.is_file(), "blob written in {}", blob.display());
    assert_eq!(
        fs::metadata(&blob).expect("metadados do blob").len(),
        attachments.size_bytes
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
    assert_eq!(c.attachments(message).len(), 1);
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
async fn expired_media_keeps_caption_and_marks_expired() {
    let c = Scenario::new("expirada").await;
    let response = c
        .deliver(image_event(
            "MSG-EXP-1",
            "the caption follows even without the image",
        ))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["situation"], "new");
    let message = Scenario::message_id(&response);
    let failed = c.wait_failed(message, "expired").await;
    assert_eq!(failed.kind, "image");
    c.wait_downloads(1).await;
    assert_eq!(c.downloads.load(Ordering::SeqCst), 1);

    let stored = c
        .store
        .messages()
        .get(c.org, c.conversations()[0].id, message)
        .expect("reads the message");
    assert_eq!(stored.text, "the caption follows even without the image");
    assert_eq!(c.attachments(message).len(), 1);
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
    let message = Scenario::message_id(&response);
    let ready = c.wait_ready(message).await;
    assert_eq!(
        c.downloads.load(Ordering::SeqCst),
        2,
        "the media fetch failure was retried once"
    );
    assert_eq!(ready.mime, "image/png");
    assert_eq!(ready.extraction_status, "pending");
    assert!(ready.stored_at.is_some());
    let blob = c.folder.join("dados").join("blobs").join(&ready.blob_path);
    assert!(blob.is_file());
    assert_eq!(
        fs::metadata(&blob).expect("blob metadata").len(),
        ready.size_bytes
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
async fn exhausted_media_fetch_failure_schedules_retry() {
    let c = Scenario::new("media-fetch-exhausted").await;
    let response = c
        .deliver(image_event("MSG-EXHAUST-1", "could not be fetched"))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["situation"], "new");
    let message = Scenario::message_id(&response);
    c.wait_downloads(poph_evolution::client::MEDIA_DOWNLOAD_RETRIES as usize + 1)
        .await;
    let pending = c
        .wait_attachments(message, |items| {
            items.len() == 1 && items[0].download_attempts >= 1
        })
        .await;
    assert_eq!(
        c.downloads.load(Ordering::SeqCst),
        poph_evolution::client::MEDIA_DOWNLOAD_RETRIES as usize + 1,
        "the retries are bounded"
    );
    assert_eq!(pending[0].media_state, "pending");
    assert_eq!(pending[0].media_reason, None);
    assert!(pending[0].download_next_attempt_at.is_some());
    let stored = c
        .store
        .messages()
        .get(c.org, c.conversations()[0].id, message)
        .expect("reads the message");
    assert_eq!(stored.text, "could not be fetched");
    assert_eq!(c.attachments(message).len(), 1);
    assert_eq!(c.pending_count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn permanent_media_400_is_not_retried_and_marks_failed() {
    let c = Scenario::new("media-permanent-400").await;
    let response = c
        .deliver(image_event("MSG-PERMANENT-400", "invalid media"))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["situation"], "new");
    let message = Scenario::message_id(&response);
    let failed = c.wait_failed(message, "download_failed").await;
    assert_eq!(failed.download_attempts, 1);
    assert_eq!(
        c.downloads.load(Ordering::SeqCst),
        1,
        "the unrelated 400 is not retried"
    );
    let stored = c
        .store
        .messages()
        .get(c.org, c.conversations()[0].id, message)
        .expect("reads the message");
    assert_eq!(stored.text, "invalid media");
    assert_eq!(c.attachments(message).len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn any_document_extension_is_downloaded_and_stored() {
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
    let message = Scenario::message_id(&response);
    let ready = c.wait_ready(message).await;
    assert_eq!(ready.kind, "document");
    assert_eq!(ready.mime, "application/zip");
    assert_eq!(ready.name, "package.zip");
    assert!(!ready.dangerous);
    assert!(ready.stored_at.is_some());
    assert_eq!(c.downloads.load(Ordering::SeqCst), 1);
    let stored = c
        .store
        .messages()
        .get(c.org, c.conversations()[0].id, message)
        .expect("reads the message");
    assert_eq!(stored.text, "the archive");
    assert_eq!(c.pending_count(), 1);
    for forbidden in ["mmg.", "directPath", "mediaKey", "fake-media-key"] {
        assert!(!response.raw.contains(forbidden));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn declared_size_above_limit_is_not_downloaded_and_marks_failed() {
    let c = Scenario::new("declarado-grande").await;
    let mut event = image_event("MSG-BIG-1", "too large to fetch");
    event["data"]["message"]["imageMessage"]["fileLength"] = json!(104_857_601u64);
    let response = c.deliver(event).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["situation"], "new");
    let message = Scenario::message_id(&response);
    let failed = c.wait_failed(message, "too_large").await;
    assert_eq!(failed.kind, "image");
    assert_eq!(
        c.downloads.load(Ordering::SeqCst),
        0,
        "the declared size above the configured limit skips the download"
    );
    let stored = c
        .store
        .messages()
        .get(c.org, c.conversations()[0].id, message)
        .expect("reads the message");
    assert_eq!(stored.text, "too large to fetch");
    assert_eq!(c.attachments(message).len(), 1);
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
            ..Default::default()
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
    assert_eq!(config.media.max_file_bytes, 104_857_600);

    let with_value = channels_from_config(
        &config,
        Some(Secret::new(EVOLUTION_KEY.to_owned())),
        &|name| (name == "POPH_EVO_SECRET_STORE").then(|| "  valor-do-segredo  ".to_owned()),
    )
    .expect("canais");
    assert_eq!(with_value.len(), 1);
    assert!(with_value[0].secret.is_some());
    assert_eq!(with_value[0].attachment_limit, 104_857_600);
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
    let conversation = c.conversations()[0].id.to_string();
    {
        let connection =
            rusqlite::Connection::open(c.store.harness_path()).expect("opens the database");
        connection
            .execute(
                "INSERT INTO outbox
                    (id, org_id, conversation_id, turn_id, seq, kind, payload_json, state,
                     attempts, created_at, sent_at, external_message_id)
                 VALUES ('out-eco-name-1', ?1, ?2, 'turn-eco-name-1', 0, 'text',
                     '{\"text\":\"echo\"}', 'sent', 1, 1795177000000, 1795177000000, 'MSG-ECO-1')",
                rusqlite::params![c.org.to_string(), &conversation],
            )
            .expect("records the confirmed send");
    }
    let echo = c.deliver(eco).await;
    assert_eq!(echo.status, StatusCode::OK, "{}", echo.raw);
    assert_eq!(echo.body["effect"], "echo");
    assert_eq!(
        c.conversations().len(),
        1,
        "the echo does not open a conversation"
    );
    assert_eq!(
        c.count("SELECT COUNT(*) FROM messages"),
        1,
        "the echo is not recorded as a message"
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
    assert_eq!(state[1].as_deref(), Some("1"));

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
async fn org_without_module_records_device_message() {
    let c = Scenario::new("device-without-module").await;

    let response = c
        .deliver(device_event("MSG-AP-2", "typed on the phone"))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["effect"], "device", "{}", response.raw);
    assert_eq!(response.body["situation"], "new", "{}", response.raw);
    let conversation = response.body["conversation_id"]
        .as_str()
        .expect("conversation id in the response")
        .to_owned();

    let message = c.one_row(
        "SELECT direction, role, origin, turn_id, author_name, text FROM messages WHERE external_id = ?1",
        "MSG-AP-2",
    );
    assert_eq!(message[0].as_deref(), Some("out"));
    assert_eq!(message[1].as_deref(), Some("assistant"));
    assert_eq!(message[2].as_deref(), Some("device"));
    assert_eq!(message[3], None);
    assert_eq!(message[4], None);
    assert_eq!(message[5].as_deref(), Some("typed on the phone"));

    let state = c.one_row(
        "SELECT status, version, assignee_id, agent_id FROM conversations WHERE id = ?1",
        &conversation,
    );
    assert_eq!(state[0].as_deref(), Some("transferred"));
    assert_eq!(state[1].as_deref(), Some("1"));
    assert_eq!(state[2], None);
    assert_eq!(state[3], Some(c.agent.to_string()));

    let audit = c.one_row(
        "SELECT actor_kind, action, entity FROM audit_log WHERE entity_id = ?1",
        &conversation,
    );
    assert_eq!(audit[0].as_deref(), Some("system"));
    assert_eq!(audit[1].as_deref(), Some("device_takeover"));
    assert_eq!(audit[2].as_deref(), Some("conversation"));
    assert_eq!(
        c.count("SELECT COUNT(*) FROM audit_log WHERE action = 'device_message'"),
        0
    );
    assert_eq!(c.count("SELECT COUNT(*) FROM turns"), 0);
    assert_eq!(c.pending_count(), 0, "no inbox pending item");
    assert_eq!(c.count("SELECT COUNT(*) FROM inbox"), 0);
    assert_eq!(c.count("SELECT COUNT(*) FROM outbox"), 0);
    let counts = c
        .store
        .conversations()
        .counts(c.org, &FilterConversations::default(), "user:viewer")
        .expect("counts the conversations");
    assert_eq!(counts.unread, 0, "a device message is never unread");

    let created = c.one_row(
        "SELECT payload FROM org_events WHERE kind = 'message.created' AND org_id = ?1",
        &c.org.to_string(),
    );
    let payload: Value =
        serde_json::from_str(created[0].as_deref().expect("payload")).expect("payload json");
    assert_eq!(payload["direction"], "out");
    assert_eq!(payload["origin"], "device");
    assert_eq!(payload["author_id"], Value::Null);
    assert_eq!(
        c.count("SELECT COUNT(*) FROM org_events WHERE kind = 'conversation.updated'"),
        1
    );

    let repeated = c
        .deliver(device_event("MSG-AP-2", "typed on the phone"))
        .await;
    assert_eq!(repeated.status, StatusCode::OK, "{}", repeated.raw);
    assert_eq!(repeated.body["situation"], "duplicate", "{}", repeated.raw);
    assert_eq!(c.count("SELECT COUNT(*) FROM messages"), 1);
    assert_eq!(c.count("SELECT COUNT(*) FROM conversations"), 1);
    assert_eq!(
        c.count("SELECT COUNT(*) FROM audit_log WHERE action = 'device_takeover'"),
        1
    );
    assert_eq!(
        c.count("SELECT COUNT(*) FROM audit_log WHERE action = 'device_message'"),
        0
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn device_message_on_existing_open_conversation_keeps_status_and_unread() {
    let c = Scenario::new("device-existing-open").await;
    let first = c.deliver(text_event("MSG-CUST-1", "hello")).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.raw);
    let conversation = c.conversations()[0].id.to_string();
    let before = c.one_row(
        "SELECT status, version, last_message_at FROM conversations WHERE id = ?1",
        &conversation,
    );
    assert_eq!(before[0].as_deref(), Some("open"));
    let inbox_before = c.pending_count();
    let unread_before = c
        .store
        .conversations()
        .counts(c.org, &FilterConversations::default(), "user:viewer")
        .expect("counts before")
        .unread;

    let response = c
        .deliver(device_event("MSG-DEV-ON-OPEN-1", "typed on the phone"))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["effect"], "device", "{}", response.raw);
    assert_eq!(response.body["situation"], "new", "{}", response.raw);
    assert_eq!(response.body["conversation_id"], conversation.as_str());

    let after = c.one_row(
        "SELECT status, version FROM conversations WHERE id = ?1",
        &conversation,
    );
    assert_eq!(after[0].as_deref(), Some("transferred"));
    assert_eq!(after[1].as_deref(), Some("2"));
    assert_eq!(c.count("SELECT COUNT(*) FROM messages"), 2);
    assert_eq!(c.count("SELECT COUNT(*) FROM turns"), 0);
    assert_eq!(c.pending_count(), inbox_before);
    assert_eq!(c.count("SELECT COUNT(*) FROM outbox"), 0);
    let unread_after = c
        .store
        .conversations()
        .counts(c.org, &FilterConversations::default(), "user:viewer")
        .expect("counts after")
        .unread;
    assert_eq!(unread_after, unread_before);
    assert_eq!(
        c.count("SELECT COUNT(*) FROM audit_log WHERE action = 'device_takeover'"),
        1
    );
    assert_eq!(
        c.count("SELECT COUNT(*) FROM audit_log WHERE action = 'device_message'"),
        0
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn device_echo_guards_hold_without_matrix() {
    let c = Scenario::new("device-echo-guards").await;
    c.deliver(text_event("MSG-ECHO-CUST-1", "hello")).await;
    let conversation = c.conversations()[0].id.to_string();
    let connection = rusqlite::Connection::open(c.store.harness_path()).expect("opens database");
    connection
        .execute(
            "INSERT INTO outbox
                (id, org_id, conversation_id, turn_id, seq, kind, payload_json, state,
                 attempts, created_at, sent_at, external_message_id)
             VALUES ('out-device-sending', ?1, ?2, 'turn-device-sending', 0, 'text',
                 '{\"text\":\"**promo**\"}', 'sending', 1, 1795177000000, NULL, NULL)",
            rusqlite::params![c.org.to_string(), &conversation],
        )
        .expect("inserts the in-progress send");

    let sending = c.deliver(device_event("MSG-ECHO-DEV-1", "*promo*")).await;
    assert_eq!(sending.status, StatusCode::OK, "{}", sending.raw);
    assert_eq!(sending.body["effect"], "echo", "{}", sending.raw);
    assert_eq!(c.count("SELECT COUNT(*) FROM messages"), 1);
    assert_eq!(
        c.count("SELECT COUNT(*) FROM audit_log WHERE action = 'device_message'"),
        0
    );
    let state = c.one_row(
        "SELECT status, version FROM conversations WHERE id = ?1",
        &conversation,
    );
    assert_eq!(state[0].as_deref(), Some("open"));
    assert_eq!(state[1].as_deref(), Some("1"));

    connection
        .execute(
            "UPDATE outbox SET state = 'pending' WHERE id = 'out-device-sending'",
            [],
        )
        .expect("moves the outbox row back to pending");
    let pending = c.deliver(device_event("MSG-ECHO-DEV-2", "*promo*")).await;
    assert_eq!(pending.status, StatusCode::OK, "{}", pending.raw);
    assert_eq!(pending.body["effect"], "echo", "{}", pending.raw);
    assert_eq!(c.count("SELECT COUNT(*) FROM messages"), 1);

    connection
        .execute(
            "INSERT INTO outbox
                (id, org_id, conversation_id, turn_id, seq, kind, payload_json, state,
                 attempts, created_at, sent_at, external_message_id)
             VALUES ('out-device-sent', ?1, ?2, 'turn-device-sent', 0, 'text',
                 '{\"text\":\"sent reply\"}', 'sent', 1, 1795177000000, 1795177000000,
                 'EVO-DEV-SENT-1')",
            rusqlite::params![c.org.to_string(), &conversation],
        )
        .expect("inserts the confirmed send");
    let sent = c.deliver(device_event("EVO-DEV-SENT-1", "any text")).await;
    assert_eq!(sent.status, StatusCode::OK, "{}", sent.raw);
    assert_eq!(sent.body["effect"], "echo", "{}", sent.raw);
    assert_eq!(c.count("SELECT COUNT(*) FROM messages"), 1);

    let different = c
        .deliver(device_event("MSG-DEV-DIFFERENT-1", "*another text*"))
        .await;
    assert_eq!(different.status, StatusCode::OK, "{}", different.raw);
    assert_eq!(different.body["effect"], "device", "{}", different.raw);
    assert_eq!(different.body["situation"], "new", "{}", different.raw);
    assert_eq!(c.count("SELECT COUNT(*) FROM messages"), 2);
    let repeated = c
        .deliver(device_event("MSG-DEV-DIFFERENT-1", "*another text*"))
        .await;
    assert_eq!(repeated.status, StatusCode::OK, "{}", repeated.raw);
    assert_eq!(repeated.body["situation"], "duplicate", "{}", repeated.raw);
    assert_eq!(c.count("SELECT COUNT(*) FROM messages"), 2);
    let state = c.one_row(
        "SELECT status, version FROM conversations WHERE id = ?1",
        &conversation,
    );
    assert_eq!(state[0].as_deref(), Some("transferred"));
    assert_eq!(state[1].as_deref(), Some("2"));
    assert_eq!(
        c.count("SELECT COUNT(*) FROM audit_log WHERE action = 'device_takeover'"),
        1
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn device_image_without_caption_stores_the_file_without_placeholder() {
    let c = Scenario::new("device-image").await;
    let mut body = image_event("MSG-DEV-IMG-1", "");
    body["data"]["key"]["fromMe"] = json!(true);
    let response = c.deliver(body).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["effect"], "device", "{}", response.raw);
    let message = c.one_row(
        "SELECT direction, role, origin, turn_id, text FROM messages WHERE external_id = ?1",
        "MSG-DEV-IMG-1",
    );
    assert_eq!(message[0].as_deref(), Some("out"));
    assert_eq!(message[1].as_deref(), Some("assistant"));
    assert_eq!(message[2].as_deref(), Some("device"));
    assert_eq!(message[3], None);
    assert_eq!(message[4].as_deref(), Some(""));
    let message_id: MessageId = c.one_row(
        "SELECT id FROM messages WHERE external_id = ?1",
        "MSG-DEV-IMG-1",
    )[0]
    .as_deref()
    .expect("message id")
    .parse()
    .expect("message id");
    let ready = c.wait_ready(message_id).await;
    assert_eq!(ready.kind, "image");
    assert_eq!(ready.name, "media.png");
    assert!(ready.stored_at.is_some());
    assert_eq!(c.downloads.load(Ordering::SeqCst), 1);
    assert_eq!(c.pending_count(), 0);
    assert_eq!(c.count("SELECT COUNT(*) FROM outbox"), 0);
    let conversation = c.conversations()[0].id.to_string();
    let state = c.one_row(
        "SELECT status FROM conversations WHERE id = ?1",
        &conversation,
    );
    assert_eq!(state[0].as_deref(), Some("transferred"));
}

#[tokio::test(flavor = "multi_thread")]
async fn device_audio_without_name_stores_the_file_without_placeholder() {
    let c = Scenario::new("device-audio").await;
    let body = json!({
        "event": "messages.upsert",
        "instance": "loja",
        "apikey": EVOLUTION_KEY,
        "destination": "http://harness.test/webhook/evolution/x/store",
        "data": {
            "key": {
                "id": "MSG-DEV-AUDIO-1",
                "remoteJid": format!("{PHONE}@s.whatsapp.net"),
                "fromMe": true
            },
            "messageType": "audioMessage",
            "message": {"audioMessage": {"mimetype": "audio/ogg", "ptt": true, "seconds": 5}},
            "messageTimestamp": 1795177000
        }
    });
    let response = c.deliver(body).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["effect"], "device", "{}", response.raw);
    let message = c.one_row(
        "SELECT direction, role, origin, text FROM messages WHERE external_id = ?1",
        "MSG-DEV-AUDIO-1",
    );
    assert_eq!(message[0].as_deref(), Some("out"));
    assert_eq!(message[1].as_deref(), Some("assistant"));
    assert_eq!(message[2].as_deref(), Some("device"));
    assert_eq!(message[3].as_deref(), Some(""));
    let message_id: MessageId = c.one_row(
        "SELECT id FROM messages WHERE external_id = ?1",
        "MSG-DEV-AUDIO-1",
    )[0]
    .as_deref()
    .expect("message id")
    .parse()
    .expect("message id");
    let ready = c.wait_ready(message_id).await;
    assert_eq!(ready.kind, "audio");
    assert_eq!(ready.name, "media.ogg");
    assert!(ready.voice);
    assert_eq!(ready.duration_ms, Some(5_000));
    assert!(
        matches!(ready.transcription_status.as_str(), "pending" | "disabled"),
        "transcription is pending or disabled without a transcription section: {}",
        ready.transcription_status
    );
    assert_eq!(c.downloads.load(Ordering::SeqCst), 1);
    assert_eq!(c.count("SELECT COUNT(*) FROM turns"), 0);
    assert_eq!(c.count("SELECT COUNT(*) FROM inbox"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn device_document_without_name_stores_the_file_without_placeholder() {
    let c = Scenario::new("device-document").await;
    let body = json!({
        "event": "messages.upsert",
        "instance": "loja",
        "apikey": EVOLUTION_KEY,
        "destination": "http://harness.test/webhook/evolution/x/store",
        "data": {
            "key": {
                "id": "MSG-DEV-DOC-1",
                "remoteJid": format!("{PHONE}@s.whatsapp.net"),
                "fromMe": true
            },
            "messageType": "documentMessage",
            "message": {"documentMessage": {"mimetype": "application/pdf"}},
            "messageTimestamp": 1795177000
        }
    });
    let response = c.deliver(body).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["effect"], "device", "{}", response.raw);
    let message = c.one_row(
        "SELECT direction, role, origin, text FROM messages WHERE external_id = ?1",
        "MSG-DEV-DOC-1",
    );
    assert_eq!(message[0].as_deref(), Some("out"));
    assert_eq!(message[1].as_deref(), Some("assistant"));
    assert_eq!(message[2].as_deref(), Some("device"));
    assert_eq!(message[3].as_deref(), Some(""));
    let message_id: MessageId = c.one_row(
        "SELECT id FROM messages WHERE external_id = ?1",
        "MSG-DEV-DOC-1",
    )[0]
    .as_deref()
    .expect("message id")
    .parse()
    .expect("message id");
    let ready = c.wait_ready(message_id).await;
    assert_eq!(ready.kind, "document");
    assert_eq!(ready.mime, "application/pdf");
    assert_eq!(ready.name, "media.pdf");
    assert!(ready.stored_at.is_some());
    assert_eq!(c.downloads.load(Ordering::SeqCst), 1);
    assert_eq!(c.count("SELECT COUNT(*) FROM turns"), 0);
    assert_eq!(c.count("SELECT COUNT(*) FROM inbox"), 0);
    assert_eq!(c.count("SELECT COUNT(*) FROM outbox"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn device_message_on_personal_channel_keeps_owner_without_matrix() {
    let c = Scenario::new_with_member("device-member-no-matrix").await;
    let integration = c.member_integration.expect("the member integration");
    let anchor = c.anchor.expect("the anchor");
    let mut body = device_event("MSG-MEMBER-DEV-2", "typed on the personal phone");
    body["instance"] = json!("member-line");
    body["destination"] = json!("http://harness.test/webhook/evolution/x/member-line");
    let response = c
        .webhook(
            "member-line",
            &c.org.to_string(),
            Some(WEBHOOK_SECRET),
            body,
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["effect"], "device", "{}", response.raw);
    assert_eq!(response.body["situation"], "new", "{}", response.raw);
    let conversation_id: ConversationId = response.body["conversation_id"]
        .as_str()
        .expect("conversation id")
        .parse()
        .expect("conversation id");
    let conversation = c
        .store
        .conversations()
        .get(c.org, conversation_id)
        .expect("reads the conversation");
    assert_eq!(conversation.status, ConversationStatus::Transferred);
    assert_eq!(conversation.agent_id, anchor);
    assert_eq!(conversation.integration_id, Some(integration));
    assert_eq!(conversation.target_department, None);
    let assignment = c
        .store
        .conversations()
        .assignments(c.org, &[conversation_id])
        .expect("reads the assignment")
        .remove(&conversation_id)
        .expect("the conversation has an assignment row");
    assert_eq!(assignment.assignee_id.as_deref(), Some(MEMBER_ACTOR));
    assert!(assignment.assigned_at.is_some());
    assert_eq!(c.count("SELECT COUNT(*) FROM turns"), 0);
    assert_eq!(c.pending_count(), 0);
    assert_eq!(c.count("SELECT COUNT(*) FROM inbox"), 0);
    assert_eq!(c.count("SELECT COUNT(*) FROM outbox"), 0);
    let audit = c.one_row(
        "SELECT actor_kind, action FROM audit_log WHERE entity_id = ?1",
        &conversation_id.to_string(),
    );
    assert_eq!(audit[0].as_deref(), Some("system"));
    assert_eq!(audit[1].as_deref(), Some("device_takeover"));
    assert_eq!(
        c.count("SELECT COUNT(*) FROM audit_log WHERE action = 'device_message'"),
        0
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn device_message_on_no_assistant_channel_keeps_department_without_matrix() {
    let c = Scenario::new_without_assistant("device-no-assist-no-matrix").await;
    let integration = c
        .no_assistant_integration
        .expect("the channel without assistant");
    let anchor = c.anchor.expect("the anchor");
    let department = c.department.expect("the department");
    let mut body = device_event("MSG-NOASSIST-DEV-2", "typed on the phone");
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
    assert_eq!(response.body["effect"], "device", "{}", response.raw);
    assert_eq!(response.body["situation"], "new", "{}", response.raw);
    let conversation_id: ConversationId = response.body["conversation_id"]
        .as_str()
        .expect("conversation id")
        .parse()
        .expect("conversation id");
    let conversation = c
        .store
        .conversations()
        .get(c.org, conversation_id)
        .expect("reads the conversation");
    assert_eq!(conversation.status, ConversationStatus::Transferred);
    assert_eq!(conversation.agent_id, anchor);
    assert_eq!(conversation.integration_id, Some(integration));
    assert_eq!(conversation.target_department, Some(department));
    let assignment = c
        .store
        .conversations()
        .assignments(c.org, &[conversation_id])
        .expect("reads the assignment")
        .remove(&conversation_id)
        .expect("the conversation has an assignment row");
    assert_eq!(assignment.assignee_id, None);
    assert_eq!(c.count("SELECT COUNT(*) FROM turns"), 0);
    assert_eq!(c.pending_count(), 0);
    assert_eq!(c.count("SELECT COUNT(*) FROM inbox"), 0);
    assert_eq!(c.count("SELECT COUNT(*) FROM outbox"), 0);
    let audit = c.one_row(
        "SELECT actor_kind, action FROM audit_log WHERE entity_id = ?1",
        &conversation_id.to_string(),
    );
    assert_eq!(audit[0].as_deref(), Some("system"));
    assert_eq!(audit[1].as_deref(), Some("device_takeover"));
    assert_eq!(
        c.count("SELECT COUNT(*) FROM audit_log WHERE action = 'device_message'"),
        0
    );
}

const CIPHER_TEST_VALUE: &str = "wa02-test-cipher-key";

type CapturedWebhookCalls = Arc<Mutex<Vec<(String, Option<String>, Value)>>>;

#[derive(Clone)]
struct FakeWebhookCapture {
    calls: CapturedWebhookCalls,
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

async fn start_fake_evolution_capturing() -> (String, CapturedWebhookCalls) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let router = Router::new()
        .route("/webhook/set/{instance}", post(capture_set_webhook))
        .with_state(FakeWebhookCapture {
            calls: Arc::clone(&calls),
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
    (format!("http://{address}"), calls)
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

        let (evolution_url, captured) = start_fake_evolution_capturing().await;

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("dados");
        config.server.port = 7480;
        config.evolution = Some(EvolutionConfig {
            url_base: evolution_url.clone(),
            webhook_base_url: webhook_base_url.map(str::to_owned),
            instances: Vec::new(),
            ..Default::default()
        });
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
        .webhook(
            &instance,
            &org,
            Some(&secret),
            state_event_for(&instance, "open"),
        )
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
        vec![
            "MESSAGES_UPSERT",
            "CONNECTION_UPDATE",
            "QRCODE_UPDATED",
            "CONTACTS_UPSERT"
        ]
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
async fn malformed_relevant_row_fails_closed_without_resolving() {
    let c = DbScenario::new("legacy-row", Some("http://harness.test")).await;
    rusqlite::Connection::open(c.store.harness_path())
        .expect("opens the database to seed the legacy row")
        .execute(
            "INSERT INTO integrations (id, org_id, agent_id, kind, status, config_json, secrets_enc, created_at, updated_at) SELECT 'legacy-fake-id', org_id, agent_id, kind, status, config_json, NULL, created_at, updated_at FROM integrations WHERE id = ?1",
            [c.integration.to_string()],
        )
        .expect("seeds the malformed legacy row");

    assert!(
        c.store.list_whatsapp_integrations().is_err(),
        "a malformed relevant row fails closed instead of being skipped"
    );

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
    assert_eq!(response.status, StatusCode::NOT_FOUND, "{}", response.raw);
    assert!(!response.raw.contains("legacy-fake-id"), "{}", response.raw);
    assert_eq!(
        c.pending_count(),
        0,
        "no channel resolves while the scan fails"
    );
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
async fn ambiguous_same_instance_name_fails_closed_and_other_org_path_gives_404() {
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
    assert_eq!(first.status, StatusCode::NOT_FOUND, "{}", first.raw);
    let second = c
        .webhook(
            "shared-instance",
            &org2.to_string(),
            Some(&secret2),
            text_event("MSG-XO-2", "second org"),
        )
        .await;
    assert_eq!(second.status, StatusCode::NOT_FOUND, "{}", second.raw);
    assert_eq!(c.pending_count(), 0, "no pending in the first org");
    assert_eq!(
        c.store
            .inbox()
            .count_pending(org2)
            .expect("second org inbox"),
        0,
        "no pending in the second org"
    );

    let swapped = c
        .webhook(
            "shared-instance",
            &c.org.to_string(),
            Some(&secret2),
            text_event("MSG-XO-3", "swapped secret"),
        )
        .await;
    assert_eq!(swapped.status, StatusCode::NOT_FOUND, "{}", swapped.raw);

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
async fn inbound_message_triggers_avatar_refresh_for_contact() {
    let c = Scenario::new("avatar-contact-trigger").await;
    c.store
        .set_integration_connection_state(c.org, c.integration, "connected")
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
        .set_integration_connection_state(c.org, c.integration, "connected")
        .expect("connects the integration");
    c.store
        .set_integration_phone(c.org, c.integration, phone)
        .expect("stores the phone");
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

    let ordinary = c
        .store
        .conversations()
        .create(
            c.org,
            NewConversation {
                agent_id: c.agent,
                integration_id: Some(c.integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511999990001".to_owned()),
                target_department: None,
            },
        )
        .expect("ordinary conversation");
    let secret = "no-assistant-case-token";
    let created = c
        .store
        .tokens()
        .create(Some(c.org), "case-check", &hash_argon2(secret))
        .expect("token");
    let bearer = format!("poph_{}_{secret}", created.id);
    let list = c
        .admin(
            reqwest::Method::GET,
            &format!("/admin/v1/orgs/{}/cases?limit=200", c.org),
            &bearer,
            None,
        )
        .await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.raw);
    assert!(!list.raw.contains(&anchor.to_string()), "{}", list.raw);
    let items = list.body["items"].as_array().expect("items");
    let anchor_case = items
        .iter()
        .find(|item| item["conversation_id"] == conversation.id.to_string())
        .expect("anchor case in list");
    assert_eq!(anchor_case.get("agent_id"), Some(&Value::Null));
    let ordinary_case = items
        .iter()
        .find(|item| item["conversation_id"] == ordinary.id.to_string())
        .expect("ordinary case in list");
    assert_eq!(ordinary_case["agent_id"], c.agent.to_string());
    let anchor_case_id = anchor_case["id"].as_str().expect("case id").to_owned();
    let anchor_case_version = anchor_case["version"].as_u64().expect("case version");
    let ordinary_case_id = ordinary_case["id"].as_str().expect("case id").to_owned();

    let detail = c
        .admin(
            reqwest::Method::GET,
            &format!("/admin/v1/orgs/{}/cases/{anchor_case_id}", c.org),
            &bearer,
            None,
        )
        .await;
    assert_eq!(detail.status, StatusCode::OK, "{}", detail.raw);
    assert!(!detail.raw.contains(&anchor.to_string()), "{}", detail.raw);
    assert_eq!(detail.body.get("agent_id"), Some(&Value::Null));
    let ordinary_detail = c
        .admin(
            reqwest::Method::GET,
            &format!("/admin/v1/orgs/{}/cases/{ordinary_case_id}", c.org),
            &bearer,
            None,
        )
        .await;
    assert_eq!(
        ordinary_detail.status,
        StatusCode::OK,
        "{}",
        ordinary_detail.raw
    );
    assert_eq!(ordinary_detail.body["agent_id"], c.agent.to_string());

    let closed = c
        .admin(
            reqwest::Method::POST,
            &format!("/admin/v1/orgs/{}/cases/{anchor_case_id}/close", c.org),
            &bearer,
            Some(anchor_case_version),
        )
        .await;
    assert_eq!(closed.status, StatusCode::OK, "{}", closed.raw);
    assert!(!closed.raw.contains(&anchor.to_string()), "{}", closed.raw);
    assert_eq!(closed.body.get("agent_id"), Some(&Value::Null));
    assert_eq!(closed.body["status"], "closed");
}

#[tokio::test(flavor = "multi_thread")]
async fn media_download_continues_after_integration_switch() {
    let c = Scenario::new_without_assistant("media-switch").await;
    let department = c.department.expect("department");
    let secret = "media-switch-token";
    let created = c
        .store
        .tokens()
        .create(Some(c.org), "media-switch", &hash_argon2(secret))
        .expect("token");
    let bearer = format!("poph_{}_{secret}", created.id);
    let version = c
        .store
        .get_org_integration(c.org, c.integration)
        .expect("reads the integration")
        .version;
    let (entered, release) = c.block_next_download("MSG-DELAY-1");
    let response = c
        .deliver(image_event("MSG-DELAY-1", "photo during switch"))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["situation"], "new", "{}", response.raw);
    let message_id = Scenario::message_id(&response);
    entered.notified().await;
    let patch = c
        .client
        .request(
            reqwest::Method::PATCH,
            format!(
                "{}/admin/v1/orgs/{}/integrations/{}",
                c.base, c.org, c.integration
            ),
        )
        .bearer_auth(&bearer)
        .header("If-Match", version.to_string())
        .json(&json!({
            "agent_id": null,
            "config_json": {"department_id": department.to_string()},
        }))
        .send()
        .await
        .expect("integration patch");
    let patch_status = patch.status();
    let patch_raw = patch.text().await.unwrap_or_default();
    assert_eq!(patch_status, StatusCode::OK, "{patch_raw}");
    release.notify_one();
    let ready = c.wait_ready(message_id).await;
    assert!(ready.stored_at.is_some());
    let conversation_id: ConversationId = c.one_row(
        "SELECT conversation_id FROM messages WHERE id = ?1",
        &message_id.to_string(),
    )[0]
    .as_deref()
    .expect("conversation id")
    .parse()
    .expect("conversation id");
    let conversation = c
        .store
        .conversations()
        .get(c.org, conversation_id)
        .expect("reads the conversation");
    assert_eq!(conversation.agent_id, c.anchor.expect("anchor"));
    assert_eq!(c.downloads.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn device_message_after_switch_to_none_uses_anchor_and_department() {
    let c = Scenario::new_without_assistant("device-switch").await;
    c.enable_matrix();
    let department = c.department.expect("department");
    let anchor = c.anchor.expect("anchor");
    let secret = "device-switch-token";
    let created = c
        .store
        .tokens()
        .create(Some(c.org), "device-switch", &hash_argon2(secret))
        .expect("token");
    let bearer = format!("poph_{}_{secret}", created.id);
    let version = c
        .store
        .get_org_integration(c.org, c.integration)
        .expect("reads the integration")
        .version;
    let patch = c
        .client
        .request(
            reqwest::Method::PATCH,
            format!(
                "{}/admin/v1/orgs/{}/integrations/{}",
                c.base, c.org, c.integration
            ),
        )
        .bearer_auth(&bearer)
        .header("If-Match", version.to_string())
        .json(&json!({
            "agent_id": null,
            "config_json": {"department_id": department.to_string()},
        }))
        .send()
        .await
        .expect("integration patch");
    assert_eq!(patch.status(), StatusCode::OK);
    let response = c
        .deliver(device_event("MSG-DEV-SWITCH", "typed after the switch"))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["effect"], "device", "{}", response.raw);
    let conversation_id: ConversationId = response.body["conversation_id"]
        .as_str()
        .expect("conversation id")
        .parse()
        .expect("conversation id");
    let conversation = c
        .store
        .conversations()
        .get(c.org, conversation_id)
        .expect("reads the conversation");
    assert_eq!(conversation.agent_id, anchor);
    assert_ne!(conversation.agent_id, c.agent);
    assert_eq!(conversation.status, ConversationStatus::Transferred);
    assert_eq!(conversation.target_department, Some(department));
    assert!(
        c.conversations()
            .iter()
            .all(|item| item.agent_id != c.agent),
        "the device message is not attached to the old assistant"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn webhook_on_member_channel_assigns_owner_without_turn_or_outbox() {
    let c = Scenario::new_with_member("member").await;
    let integration = c.member_integration.expect("the member integration");
    let anchor = c.anchor.expect("the anchor");
    let mut body = text_event("MSG-MEMBER-1", "hello for the owner");
    body["instance"] = json!("member-line");
    body["destination"] = json!("http://harness.test/webhook/evolution/x/member-line");
    let response = c
        .webhook(
            "member-line",
            &c.org.to_string(),
            Some(WEBHOOK_SECRET),
            body,
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["situation"], "new");
    no_client_data(&response);
    assert_eq!(c.pending_count(), 0, "the inbox row is inserted processed");
    let conversations = c.conversations();
    assert_eq!(conversations.len(), 1);
    let conversation = &conversations[0];
    assert_eq!(conversation.status, ConversationStatus::Transferred);
    assert_eq!(conversation.agent_id, anchor);
    assert_eq!(conversation.integration_id, Some(integration));
    assert_eq!(conversation.target_department, None);
    assert_eq!(conversation.external_peer.as_deref(), Some(PHONE));
    let assignment = c
        .store
        .conversations()
        .assignments(c.org, &[conversation.id])
        .expect("reads the assignment")
        .remove(&conversation.id)
        .expect("the conversation has an assignment row");
    assert_eq!(assignment.assignee_id.as_deref(), Some(MEMBER_ACTOR));
    assert!(assignment.assigned_at.is_some());
    let inbox_entry = c.one_row(
        "SELECT processed_at FROM inbox WHERE external_message_id = ?1",
        "MSG-MEMBER-1",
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
    assert_eq!(
        c.count("SELECT COUNT(*) FROM org_events WHERE kind = 'message.created'"),
        1
    );
    assert_eq!(
        c.count("SELECT COUNT(*) FROM org_events WHERE kind = 'conversation.updated'"),
        1
    );
    let case = c
        .store
        .cases()
        .by_conversation(c.org, conversation.id)
        .expect("reads the case")
        .expect("the case is opened");
    assert_eq!(case.agent_id, anchor);
    assert_eq!(case.status, poph_types::RecordStatus::Open);
}

#[tokio::test(flavor = "multi_thread")]
async fn device_message_on_member_channel_keeps_owner_assignee_without_turn() {
    let c = Scenario::new_with_member("member-device").await;
    c.enable_matrix();
    let integration = c.member_integration.expect("the member integration");
    let anchor = c.anchor.expect("the anchor");
    let mut body = device_event("MSG-MEMBER-DEV-1", "typed on the phone");
    body["instance"] = json!("member-line");
    body["destination"] = json!("http://harness.test/webhook/evolution/x/member-line");
    let response = c
        .webhook(
            "member-line",
            &c.org.to_string(),
            Some(WEBHOOK_SECRET),
            body.clone(),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["effect"], "device", "{}", response.raw);
    assert_eq!(response.body["situation"], "new", "{}", response.raw);
    let conversation_id: ConversationId = response.body["conversation_id"]
        .as_str()
        .expect("conversation id")
        .parse()
        .expect("conversation id");
    let conversation = c
        .store
        .conversations()
        .get(c.org, conversation_id)
        .expect("reads the conversation");
    assert_eq!(conversation.status, ConversationStatus::Transferred);
    assert_eq!(conversation.agent_id, anchor);
    assert_eq!(conversation.integration_id, Some(integration));
    assert_eq!(conversation.target_department, None);
    let assignment = c
        .store
        .conversations()
        .assignments(c.org, &[conversation_id])
        .expect("reads the assignment")
        .remove(&conversation_id)
        .expect("the conversation has an assignment row");
    assert_eq!(assignment.assignee_id.as_deref(), Some(MEMBER_ACTOR));
    assert!(assignment.assigned_at.is_some());
    assert_eq!(c.pending_count(), 0);
    assert_eq!(c.count("SELECT COUNT(*) FROM turns"), 0);
    assert_eq!(c.count("SELECT COUNT(*) FROM outbox"), 0);
    assert_eq!(c.count("SELECT COUNT(*) FROM inbox"), 0);
    assert_eq!(
        c.store
            .messages()
            .count_rows(c.org, conversation_id)
            .expect("counts messages"),
        1
    );

    let repeated = c
        .webhook(
            "member-line",
            &c.org.to_string(),
            Some(WEBHOOK_SECRET),
            body,
        )
        .await;
    assert_eq!(repeated.status, StatusCode::OK, "{}", repeated.raw);
    assert_eq!(repeated.body["situation"], "duplicate", "{}", repeated.raw);
    assert_eq!(
        c.store
            .messages()
            .count_rows(c.org, conversation_id)
            .expect("counts messages"),
        1
    );
    assert_eq!(c.conversations().len(), 1);
    assert_eq!(c.count("SELECT COUNT(*) FROM turns"), 0);
    assert_eq!(c.count("SELECT COUNT(*) FROM outbox"), 0);
}

fn current_ms() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn device_event_at_ms(id: &str, text: &str, timestamp_ms: i64) -> Value {
    let mut body = device_event(id, text);
    body["data"]["messageTimestamp"] = json!(timestamp_ms);
    body
}

fn text_event_at_ms(id: &str, text: &str, timestamp_ms: i64) -> Value {
    let mut body = text_event(id, text);
    body["data"]["messageTimestamp"] = json!(timestamp_ms);
    body
}

fn seed_agent_answer(c: &Scenario, customer_message: &str) {
    let conversation = c
        .store
        .conversations()
        .list(c.org, None, Page::with_limit(10))
        .expect("lists conversations")[0]
        .id;
    let message_id: MessageId = customer_message.parse().expect("customer message id");
    let turn = c
        .store
        .turns()
        .start_with_messages(c.org, conversation, Some(c.agent), &[message_id])
        .expect("starts the answering turn")
        .id;
    c.store
        .messages()
        .write(
            c.org,
            poph_store::NewMessage {
                conversation_id: conversation,
                direction: poph_store::Direction::Outbound,
                role: poph_store::Role::Assistant,
                origin: poph_store::Origin::Agent,
                author_name: None,
                text: "agent reply".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: Some(turn),
            },
        )
        .expect("stores the agent reply");
}

fn last_audit(c: &Scenario, conversation: &str) -> (String, Value) {
    let row = c.one_row(
        "SELECT action, detail_json FROM audit_log
          WHERE entity_id = ?1 ORDER BY created_at DESC, rowid DESC LIMIT 1",
        conversation,
    );
    (
        row[0].clone().unwrap_or_default(),
        row[1]
            .as_deref()
            .and_then(|text| serde_json::from_str(text).ok())
            .unwrap_or(Value::Null),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn v2_p5_stale_when_ai_answered_a_customer_message_sent_after_p() {
    let c = Scenario::new("v2-p5-s2").await;
    let now = current_ms();
    let p = now - 20_000;
    let customer_ts = now - 10_000;
    let response = c
        .deliver(text_event_at_ms("MSG-V2-P5-S2-IN", "question", customer_ts))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let customer_id = response.body["message_id"]
        .as_str()
        .expect("message id")
        .to_owned();
    seed_agent_answer(&c, &customer_id);
    let conversation = c.conversations()[0].id.to_string();
    let before = c.one_row(
        "SELECT status, version FROM conversations WHERE id = ?1",
        &conversation,
    );

    let device = c
        .deliver(device_event_at_ms("MSG-V2-P5-S2-DEV", "phone reply", p))
        .await;
    assert_eq!(device.status, StatusCode::OK, "{}", device.raw);
    assert_eq!(device.body["effect"], "device", "{}", device.raw);
    let after = c.one_row(
        "SELECT status, version FROM conversations WHERE id = ?1",
        &conversation,
    );
    assert_eq!(after[0].as_deref(), Some("open"));
    assert_eq!(after[1], before[1]);
    assert_eq!(
        c.count(
            "SELECT COUNT(*) FROM messages WHERE external_id = 'MSG-V2-P5-S2-DEV'
               AND origin = 'device'"
        ),
        1
    );
    let (action, detail) = last_audit(&c, &conversation);
    assert_eq!(action, "device_message");
    assert_eq!(detail["stale"], true);
    assert_eq!(
        c.count("SELECT COUNT(*) FROM audit_log WHERE action = 'device_takeover'"),
        0
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn v2_p5_stale_when_handed_back_or_closed_after_p() {
    let c = Scenario::new("v2-p5-s1").await;
    let now = current_ms();
    let p = now - 5_000;

    let first = c.deliver(text_event("MSG-V2-P5-S1-IN", "question")).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.raw);
    let conversation = c.conversations()[0].id;
    c.store
        .conversations()
        .handback_audited(c.org, conversation, "user:attendant".to_owned())
        .expect("handback");
    let before = c.one_row(
        "SELECT status, version FROM conversations WHERE id = ?1",
        &conversation.to_string(),
    );
    let device = c
        .deliver(device_event_at_ms("MSG-V2-P5-S1-DEV", "phone reply", p))
        .await;
    assert_eq!(device.status, StatusCode::OK, "{}", device.raw);
    let after = c.one_row(
        "SELECT status, version FROM conversations WHERE id = ?1",
        &conversation.to_string(),
    );
    assert_eq!(after[0].as_deref(), Some("open"));
    assert_eq!(after[1], before[1]);
    let (action, detail) = last_audit(&c, &conversation.to_string());
    assert_eq!(action, "device_message");
    assert_eq!(detail["stale"], true);

    let second = c
        .deliver(text_event("MSG-V2-P5-S1-IN-2", "another question"))
        .await;
    assert_eq!(second.status, StatusCode::OK, "{}", second.raw);
    let second_conversation = second.body["conversation_id"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| c.conversations().last().map(|conv| conv.id.to_string()))
        .expect("conversation id");
    let current = c
        .store
        .conversations()
        .list(c.org, None, Page::with_limit(10))
        .expect("list");
    let target = current
        .iter()
        .find(|item| item.external_peer.as_deref() == Some(PHONE))
        .expect("whatsapp conversation");
    let target_id = target.id;
    let target_version = target.version;
    c.store
        .conversations()
        .close_audited(
            c.org,
            target_id,
            target_version,
            "user:attendant".to_owned(),
        )
        .expect("close");
    let before_close = c.one_row(
        "SELECT status, version FROM conversations WHERE id = ?1",
        &target_id.to_string(),
    );
    let device = c
        .deliver(device_event_at_ms(
            "MSG-V2-P5-S1-CLOSED",
            "phone after close",
            p,
        ))
        .await;
    assert_eq!(device.status, StatusCode::OK, "{}", device.raw);
    let after_close = c.one_row(
        "SELECT status, version FROM conversations WHERE id = ?1",
        &target_id.to_string(),
    );
    assert_eq!(after_close[0].as_deref(), Some("closed"));
    assert_eq!(after_close[1], before_close[1]);
    let (action, detail) = last_audit(&c, &target_id.to_string());
    assert_eq!(action, "device_message");
    assert_eq!(detail["stale"], true);
    let _ = second_conversation;
}

#[tokio::test(flavor = "multi_thread")]
async fn v2_p5_ai_answer_before_phone_message_does_not_make_it_stale() {
    let c = Scenario::new("v2-p5-counter").await;
    let now = current_ms();
    let customer_ts = now - 20_000;
    let p = now - 10_000;
    let response = c
        .deliver(text_event_at_ms("MSG-V2-P5-C-IN", "question", customer_ts))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let customer_id = response.body["message_id"]
        .as_str()
        .expect("message id")
        .to_owned();
    seed_agent_answer(&c, &customer_id);
    let conversation = c.conversations()[0].id.to_string();
    let before = c.one_row(
        "SELECT status, version FROM conversations WHERE id = ?1",
        &conversation,
    );
    let device = c
        .deliver(device_event_at_ms("MSG-V2-P5-C-DEV", "phone reply", p))
        .await;
    assert_eq!(device.status, StatusCode::OK, "{}", device.raw);
    let after = c.one_row(
        "SELECT status, version FROM conversations WHERE id = ?1",
        &conversation,
    );
    assert_eq!(after[0].as_deref(), Some("transferred"));
    let before_version: u64 = before[1].as_deref().unwrap_or("0").parse().unwrap_or(0);
    let after_version: u64 = after[1].as_deref().unwrap_or("0").parse().unwrap_or(0);
    assert_eq!(after_version, before_version + 1);
    let (action, detail) = last_audit(&c, &conversation);
    assert_eq!(action, "device_takeover");
    assert_eq!(detail["transferred"], true);
}

#[tokio::test(flavor = "multi_thread")]
async fn v2_p5_closed_before_p_reopens_on_phone_message() {
    let c = Scenario::new("v2-p5-closed-before").await;
    let response = c.deliver(text_event("MSG-V2-P5-CB-IN", "question")).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let target = c.conversations()[0].clone();
    c.store
        .conversations()
        .close_audited(
            c.org,
            target.id,
            target.version,
            "user:attendant".to_owned(),
        )
        .expect("closes before P");
    let p = current_ms() + 5_000;
    let device = c
        .deliver(device_event_at_ms("MSG-V2-P5-CB-DEV", "phone later", p))
        .await;
    assert_eq!(device.status, StatusCode::OK, "{}", device.raw);
    let after = c.one_row(
        "SELECT status FROM conversations WHERE id = ?1",
        &target.id.to_string(),
    );
    assert_eq!(after[0].as_deref(), Some("transferred"));
    let (action, detail) = last_audit(&c, &target.id.to_string());
    assert_eq!(action, "device_takeover");
    assert_eq!(detail["transferred"], false);
    assert_eq!(
        c.count(&format!(
            "SELECT COUNT(*) FROM audit_log WHERE action = 'reopen' AND entity_id = '{}'",
            target.id
        )),
        1
    );
}

fn contact_counts(c: &Scenario) -> (i64, i64) {
    (
        c.count("SELECT COUNT(*) FROM channel_contacts"),
        c.count("SELECT COUNT(*) FROM org_contacts"),
    )
}

fn single_contact_channel(c: &Scenario) -> (String, Option<String>) {
    rusqlite::Connection::open(c.store.harness_path())
        .expect("opens the database to check")
        .query_row(
            "SELECT external_key, alias FROM channel_contacts",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("reads the channel contact")
}

#[tokio::test(flavor = "multi_thread")]
async fn lid_remote_jid_alt_alias_merges_contact_in_both_orders() {
    let lid = "900000000000001@lid";
    let lid_first = Scenario::new("lid-alt-lid-first").await;
    let mut first = text_event("MSG-LID-ALT-1", "first");
    first["data"]["key"]["remoteJid"] = json!(lid);
    assert_eq!(lid_first.deliver(first).await.status, StatusCode::OK);
    assert_eq!(contact_counts(&lid_first), (1, 1));
    let mut second = text_event("MSG-LID-ALT-2", "second");
    second["data"]["key"]["remoteJidAlt"] = json!(lid);
    assert_eq!(lid_first.deliver(second).await.status, StatusCode::OK);
    assert_eq!(contact_counts(&lid_first), (1, 1));
    assert_eq!(
        lid_first.count("SELECT COUNT(*) FROM org_contact_origins"),
        1
    );
    assert_eq!(
        single_contact_channel(&lid_first),
        (PHONE.to_owned(), Some(lid.to_owned()))
    );

    let phone_first = Scenario::new("lid-alt-phone-first").await;
    let mut second = text_event("MSG-LID-ALT-3", "second");
    second["data"]["key"]["remoteJidAlt"] = json!(lid);
    assert_eq!(phone_first.deliver(second).await.status, StatusCode::OK);
    assert_eq!(contact_counts(&phone_first), (1, 1));
    let mut first = text_event("MSG-LID-ALT-4", "first");
    first["data"]["key"]["remoteJid"] = json!(lid);
    assert_eq!(phone_first.deliver(first).await.status, StatusCode::OK);
    assert_eq!(contact_counts(&phone_first), (1, 1));
    assert_eq!(
        phone_first.count("SELECT COUNT(*) FROM org_contact_origins"),
        1
    );
    assert_eq!(
        single_contact_channel(&phone_first),
        (PHONE.to_owned(), Some(lid.to_owned()))
    );
    assert_eq!(
        phone_first
            .count("SELECT COUNT(*) FROM org_contacts WHERE identity = 'phone:5511999990000'"),
        1
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn broadcast_jid_message_is_recorded_without_contact() {
    let c = Scenario::new("broadcast-contact").await;
    let mut broadcast = text_event("MSG-BROADCAST-1", "broadcast");
    broadcast["data"]["key"]["remoteJid"] = json!("1700000000000@broadcast");
    let response = c.deliver(broadcast).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(contact_counts(&c), (0, 0));
    assert_eq!(c.count("SELECT COUNT(*) FROM messages"), 1);
    assert_eq!(c.count("SELECT COUNT(*) FROM inbox"), 1);
    assert_eq!(c.count("SELECT COUNT(*) FROM conversations"), 1);
    assert_eq!(
        c.count("SELECT COUNT(*) FROM org_events WHERE kind = 'contacts.changed'"),
        0
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn contacts_changed_rate_window_uses_publication_time() {
    let c = Scenario::new("contacts-rate").await;
    for index in 0..3 {
        let mut message = text_event(&format!("MSG-RATE-HTTP-{index}"), "delayed");
        message["data"]["messageTimestamp"] = json!(1795177000 + index * 60);
        let response = c.deliver(message).await;
        assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    }
    assert_eq!(contact_counts(&c), (1, 1));
    assert_eq!(
        c.count("SELECT COUNT(*) FROM org_events WHERE kind = 'contacts.changed'"),
        1
    );
    assert_eq!(
        c.count(
            "SELECT COUNT(*) FROM channel_contacts
              WHERE first_contact_at = 1795177000000
                AND last_contact_at = 1795177120000"
        ),
        1
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn out_of_order_messages_keep_original_contact_dates() {
    let c = Scenario::new("out-of-order-http").await;
    let mut newer = text_event_at_ms("MSG-OOO-HTTP-1", "newer", 1795177000000);
    newer["data"]["pushName"] = json!("Fictitious Newer");
    assert_eq!(c.deliver(newer).await.status, StatusCode::OK);
    let mut older = text_event_at_ms("MSG-OOO-HTTP-2", "older", 1795176900000);
    older["data"]["pushName"] = json!("Fictitious Older");
    assert_eq!(c.deliver(older).await.status, StatusCode::OK);
    assert_eq!(contact_counts(&c), (1, 1));
    assert_eq!(
        c.count(
            "SELECT COUNT(*) FROM channel_contacts
              WHERE first_contact_at = 1795176900000
                AND last_contact_at = 1795177000000"
        ),
        1
    );
    assert_eq!(
        c.count(
            "SELECT COUNT(*) FROM org_contacts
              WHERE first_contact_at = 1795176900000
                AND last_contact_at = 1795177000000"
        ),
        1
    );
    assert_eq!(
        c.count(
            "SELECT COUNT(*) FROM channel_contacts
              WHERE display_name = 'Fictitious Newer'"
        ),
        1
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn contacts_upsert_records_saved_name_and_ignores_updates() {
    let c = Scenario::new("contacts-upsert").await;
    let payload = json!({
        "event": "contacts.upsert",
        "instance": "loja",
        "data": [
            {
                "id": "5511990000551@s.whatsapp.net",
                "lid": "100000000000551@lid",
                "name": "Fictional Saved Name",
                "notify": "Fictional Saved Profile"
            },
            {
                "id": "5511990000552@s.whatsapp.net",
                "name": "5511990000552"
            },
            {
                "id": "120363000000000001@g.us",
                "name": "Fictional Group"
            }
        ]
    });
    let response = c.deliver(payload.clone()).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["effect"], json!("contacts"));
    assert_eq!(c.count("SELECT COUNT(*) FROM channel_contacts"), 2);
    let name = c.one_row(
        "SELECT display_name FROM channel_contacts WHERE external_key = ?1",
        "5511990000551",
    );
    assert_eq!(name[0].as_deref(), Some("Fictional Saved Name"));
    let cleared = c.one_row(
        "SELECT address_book_name FROM channel_contacts WHERE external_key = ?1",
        "5511990000552",
    );
    assert!(cleared[0].is_none());
    let repeat = c.deliver(payload).await;
    assert_eq!(repeat.status, StatusCode::OK, "{}", repeat.raw);
    assert_eq!(c.count("SELECT COUNT(*) FROM channel_contacts"), 2);
    let update = c
        .deliver(json!({
            "event": "contacts.update",
            "instance": "loja",
            "data": [{"id": "5511990000551@s.whatsapp.net", "name": "Other Name"}]
        }))
        .await;
    assert_eq!(update.status, StatusCode::OK, "{}", update.raw);
    assert_eq!(update.body["effect"], json!("none"));
    assert_eq!(c.count("SELECT COUNT(*) FROM channel_contacts"), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn contacts_upsert_for_missing_integration_gives_404() {
    let c = DbScenario::new("contacts-missing", Some("http://harness.test")).await;
    let archived: IntegrationId = c
        .store
        .create_integration(c.org, c.agent, "whatsapp".to_owned(), "archived".to_owned())
        .expect("creates the archived integration")
        .id
        .parse()
        .expect("archived integration id");
    let archived_instance = format!("poph-{}", archived.to_string().replace('-', ""));
    let archived_secret = c.cipher.webhook_secret(c.org, archived).expose().clone();
    let contacts = json!({
        "event": "contacts.upsert",
        "instance": archived_instance,
        "data": [{"id": "5511990000553@s.whatsapp.net", "name": "Fictional Archived Contact"}]
    });
    let response = c
        .webhook(
            &archived_instance,
            &c.org.to_string(),
            Some(&archived_secret),
            contacts,
        )
        .await;
    assert_eq!(response.status, StatusCode::NOT_FOUND, "{}", response.raw);
    assert_eq!(
        c.store
            .contacts()
            .sync_state(c.org, archived)
            .expect("sync state")
            .state,
        "never"
    );
}
