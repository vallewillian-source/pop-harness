use crate::common::evolution_multipart;

use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use evolution_multipart::{SendOutcome, evolution_body, owner_phone_body, simulate_send};
use poph_agent::Backoff;
use poph_evolution::{ATTACHMENT_CAP, ConfigEvolution, EvolutionClient};
use poph_server::evolution::{EvolutionChannel, EvolutionRuntime, WhatsAppResolver};
use poph_server::whatsapp_output::{WhatsAppOutput, WhatsAppOutputOptions};
use poph_store::{
    HumanMessage, HumanMessageOutcome, NewAgent, NewAttachmentFile, NewChannelInboxItem,
    NewConversation, NewHumanFile, NewHumanMessage, NewOrg, NewOutboxItem, OutboxItem, OutboxState,
    ReplyDelivery, Store,
};
use poph_types::{ConversationId, HarnessConfig, IntegrationId, MessageId, OrgId, Secret, TurnId};
use serde_json::{Value, json};

const KEY: &str = "chave-evo-saida-26c-teste";
const PHONE: &str = "5511999990000";
const OWNER_JID: &str = "5511000000001@s.whatsapp.net";
const CAP: u64 = ATTACHMENT_CAP;

static BLOB_SEQUENCE: AtomicUsize = AtomicUsize::new(0);

fn captured_logs() -> Arc<Mutex<Vec<u8>>> {
    crate::common::logs::captured_debug()
}

#[derive(Clone, Debug)]
struct Record {
    path: String,
    apikey: Option<String>,
    status: u16,
    quoted: Option<Value>,
    body: Value,
}

#[derive(Clone)]
struct FakeEvolution {
    records: Arc<Mutex<Vec<Record>>>,
    script: Arc<Mutex<VecDeque<(u16, Value)>>>,
    calls: Arc<AtomicUsize>,
}

async fn fetch_instances() -> Json<Value> {
    Json(owner_phone_body("loja", OWNER_JID))
}

async fn send_fake(
    State(evo): State<FakeEvolution>,
    Path(instance): Path<String>,
    headers: HeaderMap,
    raw: Bytes,
) -> (StatusCode, Json<Value>) {
    let body = evolution_body(&headers, &raw);
    let outcome = simulate_send(&headers, &raw);
    evo.calls.fetch_add(1, Ordering::SeqCst);
    let apikey = headers
        .get("apikey")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let position = {
        let mut records = evo.records.lock().unwrap();
        records.push(Record {
            path: format!("instancia={instance}"),
            apikey,
            status: outcome.status(),
            quoted: outcome.quoted().cloned(),
            body,
        });
        records.len()
    };
    if let SendOutcome::Rejected { status, reason } = outcome {
        return (
            StatusCode::from_u16(status).expect("rejected status"),
            Json(json!({"message": reason})),
        );
    }
    let (status, response) = evo
        .script
        .lock()
        .unwrap()
        .pop_front()
        .unwrap_or((200, json!({"key": {"id": format!("MSG-SAIDA-{position}")}})));
    (
        StatusCode::from_u16(status).expect("script status"),
        Json(response),
    )
}

async fn start_fake_evolution(
    script: Vec<(u16, Value)>,
) -> (String, FakeEvolution, tokio::task::JoinHandle<()>) {
    let evo = FakeEvolution {
        records: Arc::new(Mutex::new(Vec::new())),
        script: Arc::new(Mutex::new(script.into_iter().collect())),
        calls: Arc::new(AtomicUsize::new(0)),
    };
    let router = Router::new()
        .route("/message/sendText/{instance}", post(send_fake))
        .route("/message/sendMedia/{instance}", post(send_fake))
        .route("/instance/fetchInstances", get(fetch_instances))
        .with_state(evo.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port of the fake Evolution");
    let address = listener
        .local_addr()
        .expect("address of the fake Evolution");
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{address}"), evo, task)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Instance {
    Normal,
    MissingKey,
    ClosedPort,
}

struct Scenario {
    store: Arc<Store>,
    org: OrgId,
    wa_conversation: ConversationId,
    console_conversation: ConversationId,
    unconfigured_conversation: ConversationId,
    blobs: PathBuf,
    evo: FakeEvolution,
    output: WhatsAppOutput,
    folder: PathBuf,
    evo_task: Option<tokio::task::JoinHandle<()>>,
}

impl Scenario {
    async fn new(label: &str, mode: Instance, script: Vec<(u16, Value)>) -> Self {
        captured_logs();
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let folder = std::env::temp_dir().join(format!(
            "poph-saida-wa-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("dados")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("dados");
        config.server.port = 7481;
        config.validate().expect("valid configuration");
        let blobs = config.blobs();

        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let org = store
            .orgs()
            .create(NewOrg {
                name: "Output Store".to_owned(),
                slug: "loja-saida".to_owned(),
                config_json: String::new(),
            })
            .expect("creates the org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Output Attendant".to_owned(),
                    slug: "atendente-saida".to_owned(),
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
        let outside_config: IntegrationId = store
            .create_integration(org, agent, "console".to_owned(), "active".to_owned())
            .expect("creates the integration outside the configuration")
            .id
            .parse()
            .expect("integration id");

        let wa_conversation = store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: Some(integration),
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(PHONE.to_owned()),
                    target_department: None,
                },
            )
            .expect("cria a conversa de WhatsApp")
            .id;
        let console_conversation = store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: None,
                    channel: "console".to_owned(),
                    external_peer: None,
                    target_department: None,
                },
            )
            .expect("cria a conversa do console")
            .id;
        let unconfigured_conversation = store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: Some(outside_config),
                    channel: "whatsapp".to_owned(),
                    external_peer: Some("5511888880000".to_owned()),
                    target_department: None,
                },
            )
            .expect("creates the conversation outside the configuration")
            .id;

        let (url, evo, evo_task) = start_fake_evolution(script).await;
        let address = match mode {
            Instance::ClosedPort => "http://127.0.0.1:1".to_owned(),
            _ => url,
        };
        let key = if mode == Instance::MissingKey {
            None
        } else {
            Some(Secret::new(KEY.to_owned()))
        };
        let client = key.map(|key| {
            EvolutionClient::new(
                ConfigEvolution::new(address, "loja", key).expect("fake Evolution configuration"),
            )
            .expect("fake Evolution client")
        });
        let channels = vec![EvolutionChannel {
            org,
            instance: "loja".to_owned(),
            integration,
            secret: None,
            client,
            attachment_limit: ATTACHMENT_CAP,
        }];
        let options = WhatsAppOutputOptions {
            backoff: Backoff {
                base: Duration::from_millis(1),
                factor: 2,
                cap: Duration::from_millis(5),
            },
            ..WhatsAppOutputOptions::default()
        };
        let output = WhatsAppOutput::new(Arc::clone(&store), &channels, blobs.clone(), options);

        Self {
            store,
            org,
            wa_conversation,
            console_conversation,
            unconfigured_conversation,
            blobs,
            evo,
            output,
            folder,
            evo_task: Some(evo_task),
        }
    }

    fn enqueue(
        &self,
        conversation: ConversationId,
        seq: u32,
        kind: &str,
        content: Value,
    ) -> OutboxItem {
        let (_, item) = self
            .store
            .outbox()
            .enqueue(
                self.org,
                NewOutboxItem {
                    conversation_id: conversation,
                    turn_id: TurnId::generate(),
                    seq,
                    kind: kind.to_owned(),
                    content_json: content.to_string(),
                },
            )
            .expect("queues the output");
        item
    }

    fn text(&self, text: &str) -> OutboxItem {
        self.enqueue(self.wa_conversation, 0, "text", json!({ "text": text }))
    }

    fn state(&self, item: &OutboxItem) -> OutboxItem {
        self.store
            .outbox()
            .get(self.org, item.id)
            .expect("reads the outbox item")
    }

    fn records(&self) -> Vec<Record> {
        self.evo.records.lock().unwrap().clone()
    }

    fn calls(&self) -> usize {
        self.evo.calls.load(Ordering::SeqCst)
    }

    fn write_blob(&self, sha: &str, bytes: &[u8]) -> String {
        let relative = format!("{}/{sha}", self.org);
        let path = self.blobs.join(&relative);
        fs::create_dir_all(path.parent().unwrap()).expect("pasta do blob");
        fs::write(&path, bytes).expect("grava o blob");
        relative
    }

    fn integration(&self) -> IntegrationId {
        self.store
            .conversations()
            .get(self.org, self.wa_conversation)
            .expect("reads the WhatsApp conversation")
            .integration_id
            .expect("the WhatsApp conversation has an integration")
    }

    fn customer_message(&self, external_id: &str, text: &str) -> MessageId {
        let peer = PHONE;
        let integration = self.integration();
        let event = json!({
            "integration": integration.to_string(),
            "external_id": external_id,
            "peer": peer,
            "sender": null,
            "text": text,
            "attachments": [],
            "occurred_at": 1,
            "metadata": {
                "canal": "whatsapp",
                "remote_jid": format!("{peer}@s.whatsapp.net"),
                "from_me": false,
                "grupo": false,
                "instance": "loja",
            }
        });
        self.store
            .inbox()
            .receive_from_channel(
                self.org,
                NewChannelInboxItem {
                    integration_id: integration,
                    channel: "whatsapp".to_owned(),
                    external_id: external_id.to_owned(),
                    peer: peer.to_owned(),
                    event_json: event.to_string(),
                    text: text.to_owned(),
                    attachments: Vec::new(),
                    customer_name: Some("Ana".to_owned()),
                },
            )
            .expect("receives the customer message")
            .message
            .id
    }

    fn human_message(
        &self,
        client_message_id: &str,
        text: &str,
        reply: Option<MessageId>,
    ) -> HumanMessage {
        let sent = format!("**[Ana]**:\n{text}");
        let outcome = self
            .store
            .messages()
            .register_response_human_message(
                self.org,
                self.wa_conversation,
                NewHumanMessage {
                    client_message_id,
                    raw_text: text,
                    sent_text: &sent,
                    author_id: "user:ana",
                    author_name: "Ana",
                    attachment_ids: &[],
                },
                reply,
            )
            .expect("registers the human message");
        match outcome {
            HumanMessageOutcome::Stored(human) => *human,
            other => panic!("expected stored human message, got {other:?}"),
        }
    }

    fn human_file(
        &self,
        client_message_id: &str,
        name: &str,
        mime: &str,
        bytes: &[u8],
        caption: &str,
        reply: Option<MessageId>,
    ) -> HumanMessage {
        let sha = format!("{:064x}", BLOB_SEQUENCE.fetch_add(1, Ordering::SeqCst) + 1);
        let relative = self.write_blob(&sha, bytes);
        let outcome = self
            .store
            .messages()
            .record_human_file(
                self.org,
                self.wa_conversation,
                NewHumanFile {
                    client_message_id,
                    author_id: "user:ana",
                    author_name: "Ana",
                    caption,
                    file: NewAttachmentFile {
                        name,
                        mime,
                        size_bytes: bytes.len() as u64,
                        sha256: &sha,
                        blob_path: &relative,
                        extracted_text: None,
                        extraction_status: "skipped",
                    },
                    stored_at: Some(self.store.now()),
                },
                reply,
            )
            .expect("records the human file");
        match outcome {
            HumanMessageOutcome::Stored(human) => *human,
            other => panic!("expected stored human file, got {other:?}"),
        }
    }

    fn set_attachment_kind(&self, message_id: MessageId, kind: &str) {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("opens sqlite");
        conn.execute(
            "UPDATE attachments SET kind = ?3 WHERE org_id = ?1 AND message_id = ?2",
            rusqlite::params![self.org.to_string(), message_id.to_string(), kind],
        )
        .expect("updates the attachment kind");
    }

    fn delivery(&self, message_id: MessageId) -> Option<ReplyDelivery> {
        self.store
            .replies()
            .load_for_messages(self.org, self.wa_conversation, &[message_id])
            .expect("loads the reply")
            .get(&message_id)
            .and_then(|reply| reply.delivery)
    }

    fn message_updated_payloads(&self, message_id: MessageId) -> Vec<Value> {
        let wanted = message_id.to_string();
        self.store
            .org_events()
            .list_since(self.org, None, 1000)
            .expect("lists org events")
            .into_iter()
            .filter(|event| event.kind == "message.updated")
            .map(|event| serde_json::from_str::<Value>(&event.payload).expect("event payload"))
            .filter(|payload| {
                payload.get("message_id").and_then(Value::as_str) == Some(wanted.as_str())
            })
            .collect()
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        if let Some(task) = self.evo_task.take() {
            task.abort();
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[tokio::test]
async fn text_goes_out_once_in_channel_format_with_key_only_in_header() {
    let scenario = Scenario::new("feliz", Instance::Normal, vec![]).await;
    let item = scenario.text("hello, how are you?");

    let report = scenario.output.cycle().await.expect("ciclo");

    assert_eq!(report.sent, 1, "{report:?}");
    assert_eq!(scenario.state(&item).state, OutboxState::Sent);
    let records = scenario.records();
    assert_eq!(records.len(), 1, "one request, without repetition");
    assert_eq!(records[0].path, "instancia=loja");
    assert_eq!(records[0].apikey.as_deref(), Some(KEY));
    assert_eq!(records[0].body["number"], PHONE);
    assert_eq!(records[0].body["text"], "hello, how are you?");
    assert!(
        !records[0].body.to_string().contains(KEY),
        "the key does not go in the body"
    );
}

#[tokio::test]
async fn text_over_4000_is_cut_into_one_message() {
    let scenario = Scenario::new("longo", Instance::Normal, vec![]).await;
    let text = "a".repeat(5000);
    let item = scenario.text(&text);

    let report = scenario.output.cycle().await.expect("ciclo");

    assert_eq!(report.sent, 1, "{report:?}");
    assert_eq!(scenario.state(&item).state, OutboxState::Sent);
    let records = scenario.records();
    assert_eq!(records.len(), 1, "a single message, never split");
    let sent = records[0].body["text"].as_str().expect("texto");
    assert_eq!(sent.chars().count(), 4000, "corta no limite do canal");
    assert!(sent.ends_with('…'), "it ends with an ellipsis");
}

#[tokio::test]
async fn library_file_goes_out_as_media_with_blob() {
    let scenario = Scenario::new("midia", Instance::Normal, vec![]).await;
    let content = b"%PDF-1.4 conteudo de teste".to_vec();
    let blob = scenario.write_blob(&"b".repeat(64), &content);
    let item = scenario.enqueue(
        scenario.wa_conversation,
        1,
        "file",
        json!({
            "blob_ref": blob,
            "file_id": "01a1f6a5-cd9b-7000-8000-000000000000",
            "name": "manual.pdf",
            "mime": "application/pdf",
            "size_bytes": content.len(),
            "sha256": "b".repeat(64),
        }),
    );

    let report = scenario.output.cycle().await.expect("ciclo");

    assert_eq!(report.sent, 1, "{report:?}");
    assert_eq!(scenario.state(&item).state, OutboxState::Sent);
    let records = scenario.records();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].body["mediatype"], "document");
    assert_eq!(records[0].body["fileName"], "manual.pdf");
    let media = records[0].body["media"]
        .as_str()
        .expect("content in base64");
    assert_eq!(
        media.len(),
        content.len().div_ceil(3) * 4,
        "the base64 size matches the blob"
    );
}

#[tokio::test]
async fn file_over_16mb_is_not_sent_and_turn_text_continues() {
    let scenario = Scenario::new("teto", Instance::Normal, vec![]).await;
    let text = scenario.enqueue(
        scenario.wa_conversation,
        0,
        "text",
        json!({ "text": "segue o arquivo" }),
    );
    let large = scenario.enqueue(
        scenario.wa_conversation,
        1,
        "file",
        json!({
            "blob_ref": format!("{}/{}", scenario.org, "c".repeat(64)),
            "arquivo_id": "01a1f6a5-cd9b-7000-8000-000000000001",
            "name": "catalogo.pdf",
            "mime": "application/pdf",
            "size_bytes": CAP + 1,
            "sha256": "c".repeat(64),
        }),
    );

    let report = scenario.output.cycle().await.expect("ciclo");

    assert_eq!(report.sent, 1, "o texto sai: {report:?}");
    assert_eq!(
        report.permanent_failures, 1,
        "the file does not go out: {report:?}"
    );
    assert_eq!(scenario.state(&text).state, OutboxState::Sent);
    let file = scenario.state(&large);
    assert_eq!(file.state, OutboxState::Failed);
    assert!(file.last_error.is_some(), "o motivo fica registrado");
    assert_eq!(
        scenario.calls(),
        1,
        "only the text arrived at Evolution; the file was refused before the call"
    );
}

#[tokio::test]
async fn error_5xx_returns_to_queue_and_retries_only_on_next_attempt() {
    let scenario = Scenario::new(
        "transitoria",
        Instance::Normal,
        vec![(500, json!({"message": "erro interno da Evolution"}))],
    )
    .await;
    let item = scenario.text("attempt that fails");

    let first = scenario.output.cycle().await.expect("first cycle");

    assert_eq!(first.transient_failures, 1, "{first:?}");
    assert_eq!(
        scenario.calls(),
        1,
        "a 5xx does not fire a second request within the same attempt"
    );
    let after = scenario.state(&item);
    assert_eq!(after.state, OutboxState::Sending, "goes back to the queue");
    assert_eq!(after.attempts, 1);
    assert!(after.last_error.is_some());

    tokio::time::sleep(Duration::from_millis(30)).await;
    let second = scenario.output.cycle().await.expect("second cycle");

    assert_eq!(second.sent, 1, "{second:?}");
    assert_eq!(scenario.state(&item).state, OutboxState::Sent);
    assert_eq!(
        scenario.calls(),
        2,
        "the repetition came only on the next attempt"
    );
}

#[tokio::test]
async fn transient_failure_that_never_clears_exhausts_attempts_and_fails() {
    let script = (0..8)
        .map(|_| (500, json!({"message": "unavailable"})))
        .collect();
    let scenario = Scenario::new("esgota", Instance::Normal, script).await;
    let item = scenario.text("nunca passa");

    for _ in 0..8 {
        scenario.output.cycle().await.expect("ciclo");
        tokio::time::sleep(Duration::from_millis(8)).await;
    }
    assert_eq!(scenario.calls(), 8, "one request per attempt");
    assert_eq!(scenario.state(&item).attempts, 8);

    let report = scenario.output.cycle().await.expect("ciclo final");

    assert_eq!(report.exhausted, 1, "{report:?}");
    assert_eq!(
        scenario.calls(),
        8,
        "after exhausting, nothing else goes out"
    );
    let after = scenario.state(&item);
    assert_eq!(after.state, OutboxState::Failed);
    assert_eq!(
        after.last_error.as_deref(),
        Some("sending attempts exhausted")
    );
}

#[tokio::test]
async fn error_4xx_is_final_no_retry_and_no_phone_leak() {
    let scenario = Scenario::new(
        "definitivo",
        Instance::Normal,
        vec![(
            400,
            json!({"message": format!("the number {PHONE}@s.whatsapp.net does not exist in WhatsApp")}),
        )],
    )
    .await;
    let item = scenario.text("for an invalid number");

    let first = scenario.output.cycle().await.expect("first cycle");

    assert_eq!(first.permanent_failures, 1, "{first:?}");
    let after = scenario.state(&item);
    assert_eq!(after.state, OutboxState::Failed);
    let error = after.last_error.clone().unwrap_or_default();
    assert!(
        !error.contains(PHONE),
        "the phone does not go to the database: {error}"
    );
    assert!(
        !error.contains("s.whatsapp"),
        "the JID does not go to the database: {error}"
    );

    tokio::time::sleep(Duration::from_millis(30)).await;
    scenario.output.cycle().await.expect("second cycle");

    assert_eq!(scenario.calls(), 1, "4xx is never retried");
    assert_eq!(scenario.state(&item).state, OutboxState::Failed);
}

#[tokio::test]
async fn network_down_is_transient() {
    let scenario = Scenario::new("rede", Instance::ClosedPort, vec![]).await;
    let item = scenario.text("without network");

    let report = scenario.output.cycle().await.expect("ciclo");

    assert_eq!(report.transient_failures, 1, "{report:?}");
    assert_eq!(scenario.state(&item).state, OutboxState::Sending);
}

#[tokio::test]
async fn console_and_unconfigured_integration_conversations_are_untouched() {
    let scenario = Scenario::new("alheios", Instance::Normal, vec![]).await;
    let console = scenario.enqueue(
        scenario.console_conversation,
        0,
        "text",
        json!({"text": "do console"}),
    );
    let outside = scenario.enqueue(
        scenario.unconfigured_conversation,
        0,
        "text",
        json!({"text": "from another integration"}),
    );

    let report = scenario.output.cycle().await.expect("ciclo");

    assert_eq!(
        report,
        Default::default(),
        "nothing was counted as from this consumer"
    );
    assert_eq!(scenario.calls(), 0);
    assert_eq!(scenario.state(&console).state, OutboxState::Pending);
    assert_eq!(scenario.state(&console).attempts, 0);
    assert_eq!(scenario.state(&outside).state, OutboxState::Pending);
    assert_eq!(scenario.state(&outside).attempts, 0);
}

#[tokio::test]
async fn without_evolution_key_message_stays_pending_and_does_not_fail() {
    let scenario = Scenario::new("without-key", Instance::MissingKey, vec![]).await;
    let item = scenario.text("espera a chave");

    let report = scenario.output.cycle().await.expect("ciclo");

    assert_eq!(report.deferred, 1, "{report:?}");
    let after = scenario.state(&item);
    assert_eq!(
        after.state,
        OutboxState::Pending,
        "it does not become a failure"
    );
    assert_eq!(after.attempts, 0, "nenhuma tentativa gasta");
    assert_eq!(scenario.calls(), 0);
}

#[tokio::test]
async fn key_and_phone_do_not_appear_in_log() {
    let scenario = Scenario::new(
        "logs",
        Instance::Normal,
        vec![(
            400,
            json!({"message": format!("invalid number {PHONE}@s.whatsapp.net")}),
        )],
    )
    .await;
    scenario.text("message to the invalid number");
    scenario.output.cycle().await.expect("ciclo");
    let transient = Scenario::new(
        "logs-5xx",
        Instance::Normal,
        vec![(503, json!({"message": "unavailable"}))],
    )
    .await;
    transient.text("message with a transient failure");
    transient.output.cycle().await.expect("ciclo");
    tracing::warn!(mark = "marca-de-teste-saida-26c", "test control line");

    let logs = String::from_utf8_lossy(&captured_logs().lock().unwrap()).to_string();
    assert!(
        logs.contains("marca-de-teste-saida-26c"),
        "the log capture must be active for the test to count"
    );
    assert!(!logs.contains(KEY), "the key does not appear in the log");
    assert!(
        !logs.contains(PHONE),
        "the phone does not appear in the log"
    );
    assert!(
        !logs.contains("s.whatsapp"),
        "the JID does not appear in the log"
    );
}

fn line_with(registration: &str, phrase: &str, chunk: &str) -> String {
    registration
        .lines()
        .find(|line| line.contains(phrase) && line.contains(chunk))
        .unwrap_or_default()
        .to_owned()
}

#[tokio::test]
async fn sent_and_deferred_send_leave_one_line_each_without_sensitive_data() {
    const TEXT_SENT: &str = "message that will go out";
    const TEXT_DEFERRED: &str = "message that will be deferred";

    let sent = Scenario::new("log-enviado", Instance::Normal, vec![]).await;
    let item_ok = sent.text(TEXT_SENT);
    sent.output.cycle().await.expect("ciclo");
    assert_eq!(sent.state(&item_ok).state, OutboxState::Sent);

    let deferred = Scenario::new(
        "log-adiado",
        Instance::Normal,
        vec![(503, json!({"message": "unavailable"}))],
    )
    .await;
    let deferred_item = deferred.text(TEXT_DEFERRED);
    deferred.output.cycle().await.expect("ciclo");
    assert_eq!(deferred.state(&deferred_item).state, OutboxState::Sending);

    let registration = String::from_utf8_lossy(&captured_logs().lock().unwrap()).into_owned();
    let ok_line = line_with(
        &registration,
        "WhatsApp outbox item sent",
        &sent.wa_conversation.to_string(),
    );
    assert!(
        !ok_line.is_empty(),
        "the sending left no log line (or the capture is empty)"
    );
    assert!(ok_line.contains("texto"), "tipo ausente: {ok_line}");

    let deferred_line = line_with(
        &registration,
        "WhatsApp sending deferred",
        &deferred.wa_conversation.to_string(),
    );
    assert!(!deferred_line.is_empty(), "the deferral left no log line");
    assert!(
        deferred_line.contains("attempt=1"),
        "the line does not say the attempt number: {deferred_line}"
    );
    assert!(
        deferred_line.contains("unavailable"),
        "the line does not say the reason: {deferred_line}"
    );

    for forbidden in [KEY, PHONE, "s.whatsapp", TEXT_SENT, TEXT_DEFERRED] {
        assert!(
            !registration.contains(forbidden),
            "the outbox log leaked `{forbidden}`"
        );
    }
}

const EVO_ID: &str = "MSG-SAIDA-1";

#[tokio::test]
async fn sent_text_stores_id_returned_by_evolution() {
    let scenario = Scenario::new("id-texto", Instance::Normal, vec![]).await;
    let item = scenario.text("hello with id");

    let report = scenario.output.cycle().await.expect("ciclo");

    assert_eq!(report.sent, 1, "{report:?}");
    let stored = scenario
        .store
        .outbox()
        .external_id(scenario.org, item.id)
        .expect("reads the external id");
    assert_eq!(
        stored.as_deref(),
        Some(EVO_ID),
        "the id of the sending reply must stay in the outbox"
    );
    assert_eq!(scenario.state(&item).state, OutboxState::Sent);
}

#[tokio::test]
async fn sent_file_stores_id_returned_by_evolution() {
    let scenario = Scenario::new(
        "id-arquivo",
        Instance::Normal,
        vec![(201, json!({"key": {"id": "MSG-ARQUIVO-7"}}))],
    )
    .await;
    let content = b"%PDF-1.4 with id".to_vec();
    let blob = scenario.write_blob(&"d".repeat(64), &content);
    let item = scenario.enqueue(
        scenario.wa_conversation,
        2,
        "file",
        json!({
            "blob_ref": blob,
            "file_id": "01a1f6a5-cd9b-7000-8000-000000000002",
            "name": "contrato.pdf",
            "mime": "application/pdf",
            "size_bytes": content.len(),
            "sha256": "d".repeat(64),
        }),
    );

    let report = scenario.output.cycle().await.expect("ciclo");

    assert_eq!(report.sent, 1, "{report:?}");
    assert_eq!(
        scenario
            .store
            .outbox()
            .external_id(scenario.org, item.id)
            .expect("reads the external id")
            .as_deref(),
        Some("MSG-ARQUIVO-7"),
        "the file sending also keeps the id"
    );
}

#[tokio::test]
async fn failed_send_stores_no_id() {
    let refused = Scenario::new(
        "id-recusado",
        Instance::Normal,
        vec![(400, json!({"message": "invalid number"}))],
    )
    .await;
    let refused_item = refused.text("will not go out");
    let report = refused.output.cycle().await.expect("ciclo");
    assert_eq!(report.permanent_failures, 1, "{report:?}");
    assert_eq!(
        refused
            .store
            .outbox()
            .external_id(refused.org, refused_item.id)
            .expect("reads the external id"),
        None,
        "a refused sending may not keep the id"
    );

    let deferred = Scenario::new(
        "id-adiado",
        Instance::Normal,
        vec![(503, json!({"message": "unavailable"}))],
    )
    .await;
    let deferred_item = deferred.text("try later");
    let report = deferred.output.cycle().await.expect("ciclo");
    assert_eq!(report.transient_failures, 1, "{report:?}");
    assert_eq!(
        deferred
            .store
            .outbox()
            .external_id(deferred.org, deferred_item.id)
            .expect("reads the external id"),
        None,
        "a deferred sending may not keep the id"
    );
}

#[tokio::test]
async fn channel_without_id_in_response_sends_and_stays_without_id() {
    let scenario = Scenario::new(
        "id-ausente",
        Instance::Normal,
        vec![(200, json!({"status": "ok"}))],
    )
    .await;
    let item = scenario.text("without an id in the response");

    let report = scenario.output.cycle().await.expect("ciclo");

    assert_eq!(report.sent, 1, "{report:?}");
    assert_eq!(scenario.state(&item).state, OutboxState::Sent);
    assert_eq!(
        scenario
            .store
            .outbox()
            .external_id(scenario.org, item.id)
            .expect("reads the external id"),
        None
    );
}

#[tokio::test]
async fn channel_created_after_output_built_gets_pending_reply_sent() {
    captured_logs();
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let folder =
        std::env::temp_dir().join(format!("poph-saida-wa-db-{}-{stamp}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(folder.join("dados")).expect("data folder");
    let mut config = HarnessConfig::default();
    config.data.directory = folder.join("dados");
    config.validate().expect("valid configuration");
    let blobs = config.blobs();
    let store = Arc::new(Store::open(&config).expect("opens the database"));
    let org = store
        .orgs()
        .create(NewOrg {
            name: "Db Output Store".to_owned(),
            slug: "loja-saida-db".to_owned(),
            config_json: String::new(),
        })
        .expect("creates the org")
        .id;
    let agent = store
        .agents()
        .create(
            org,
            NewAgent {
                name: "Db Output Attendant".to_owned(),
                slug: "atendente-saida-db".to_owned(),
                ..Default::default()
            },
        )
        .expect("creates the agent")
        .id;

    let (url, evo, evo_task) = start_fake_evolution(vec![]).await;
    let runtime =
        EvolutionRuntime::new(url, Secret::new(KEY.to_owned())).expect("Evolution runtime");
    let resolver = WhatsAppResolver::new(
        Arc::clone(&store),
        Vec::new(),
        Some(Arc::new(runtime)),
        None,
        None,
    );
    let output = WhatsAppOutput::new(
        Arc::clone(&store),
        resolver,
        blobs,
        WhatsAppOutputOptions {
            backoff: Backoff {
                base: Duration::from_millis(1),
                factor: 2,
                cap: Duration::from_millis(5),
            },
            ..WhatsAppOutputOptions::default()
        },
    );

    let integration: IntegrationId = store
        .create_integration(org, agent, "whatsapp".to_owned(), "active".to_owned())
        .expect("creates the integration after the output was built")
        .id
        .parse()
        .expect("integration id");
    let wa_conversation = store
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: agent,
                integration_id: Some(integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some(PHONE.to_owned()),
                target_department: None,
            },
        )
        .expect("creates the WhatsApp conversation")
        .id;
    let console_integration: IntegrationId = store
        .create_integration(org, agent, "console".to_owned(), "active".to_owned())
        .expect("creates the console integration")
        .id
        .parse()
        .expect("integration id");
    let console_conversation = store
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: agent,
                integration_id: Some(console_integration),
                channel: "console".to_owned(),
                external_peer: None,
                target_department: None,
            },
        )
        .expect("creates the console conversation")
        .id;

    let (_, sent_item) = store
        .outbox()
        .enqueue(
            org,
            NewOutboxItem {
                conversation_id: wa_conversation,
                turn_id: TurnId::generate(),
                seq: 0,
                kind: "text".to_owned(),
                content_json: json!({ "text": "reply for the database channel" }).to_string(),
            },
        )
        .expect("queues the reply");
    let (_, console_item) = store
        .outbox()
        .enqueue(
            org,
            NewOutboxItem {
                conversation_id: console_conversation,
                turn_id: TurnId::generate(),
                seq: 0,
                kind: "text".to_owned(),
                content_json: json!({ "text": "console reply" }).to_string(),
            },
        )
        .expect("queues the console reply");

    let report = output.cycle().await.expect("cycle");

    assert_eq!(report.sent, 1, "{report:?}");
    assert_eq!(report.deferred, 0, "{report:?}");
    let records = evo.records.lock().unwrap().clone();
    assert_eq!(records.len(), 1, "one request to the fake Evolution");
    let effective = format!("poph-{}", integration.to_string().replace('-', ""));
    assert_eq!(records[0].path, format!("instancia={effective}"));
    assert_eq!(records[0].apikey.as_deref(), Some(KEY));
    assert_eq!(records[0].body["text"], "reply for the database channel");
    assert_eq!(
        store
            .outbox()
            .get(org, sent_item.id)
            .expect("reads item")
            .state,
        OutboxState::Sent
    );
    let untouched = store
        .outbox()
        .get(org, console_item.id)
        .expect("reads console item");
    assert_eq!(untouched.state, OutboxState::Pending);
    assert_eq!(untouched.attempts, 0);

    evo_task.abort();
    let _ = fs::remove_dir_all(&folder);
}

#[tokio::test]
async fn text_reply_sends_quote_and_marks_delivery_sent() {
    let scenario = Scenario::new("reply-text", Instance::Normal, vec![]).await;
    let target = scenario.customer_message("WA-TARGET-1", "customer original");
    let reply = scenario.human_message("client-reply-1", "answer", Some(target));

    let report = scenario.output.cycle().await.expect("cycle");

    assert_eq!(report.sent, 1, "{report:?}");
    assert_eq!(scenario.state(&reply.outbox).state, OutboxState::Sent);
    let records = scenario.records();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].status, 200);
    let quoted = records[0]
        .quoted
        .as_ref()
        .expect("the simulator accepted the quote");
    assert_eq!(quoted["key"]["id"], "WA-TARGET-1");
    assert_eq!(
        quoted["key"]["remoteJid"],
        format!("{PHONE}@s.whatsapp.net")
    );
    assert_eq!(
        quoted["key"]["participant"],
        format!("{PHONE}@s.whatsapp.net")
    );
    assert!(quoted["key"].get("fromMe").is_none());
    assert_eq!(quoted["message"]["conversation"], "customer original");
    assert_eq!(
        scenario.delivery(reply.message.id),
        Some(ReplyDelivery::Sent)
    );
    let updated = scenario.message_updated_payloads(reply.message.id);
    assert_eq!(updated.len(), 1, "{updated:?}");
    assert_eq!(updated[0].as_object().expect("object").len(), 1);
    assert_eq!(
        updated[0],
        json!({"message_id": reply.message.id.to_string()})
    );
}

#[tokio::test]
async fn quote_text_is_what_was_sent_with_the_attendant_prefix() {
    let scenario = Scenario::new("reply-prefix", Instance::Normal, vec![]).await;
    let original = scenario.human_message("client-original", "local answer", None);
    scenario.output.cycle().await.expect("first cycle");
    assert_eq!(scenario.state(&original.outbox).state, OutboxState::Sent);
    let first_id = scenario
        .store
        .outbox()
        .external_id(scenario.org, original.outbox.id)
        .expect("reads the external id")
        .expect("the first send has an id");
    assert_eq!(first_id, "MSG-SAIDA-1");

    let reply = scenario.human_message(
        "client-reply-own",
        "reply to own",
        Some(original.message.id),
    );
    let report = scenario.output.cycle().await.expect("second cycle");

    assert_eq!(report.sent, 1, "{report:?}");
    let records = scenario.records();
    assert_eq!(records.len(), 2);
    assert!(records[0].body.get("quoted").is_none());
    assert_eq!(records[1].status, 200);
    let quoted = records[1]
        .quoted
        .as_ref()
        .expect("the simulator accepted the quote");
    assert_eq!(quoted["key"]["id"], first_id);
    assert_eq!(quoted["key"]["participant"], OWNER_JID);
    assert_eq!(
        quoted["message"]["conversation"],
        "**[Ana]**:\nlocal answer"
    );
    assert!(records[1].body["quoted"]["key"].get("fromMe").is_none());
    assert_eq!(
        scenario.delivery(reply.message.id),
        Some(ReplyDelivery::Sent)
    );
}

#[tokio::test]
async fn reply_to_message_still_in_queue_resolves_its_address_when_sending() {
    let scenario = Scenario::new(
        "reply-queued",
        Instance::Normal,
        vec![
            (200, json!({"key": {"id": "MSG-ORIGINAL-1"}})),
            (200, json!({"key": {"id": "MSG-REPLY-2"}})),
        ],
    )
    .await;
    let original = scenario.human_message("client-orig-queue", "first message", None);
    let reply = scenario.human_message("client-reply-queue", "answer", Some(original.message.id));
    assert!(
        scenario
            .store
            .outbox()
            .blocked_by_earlier(scenario.org, reply.outbox.id)
            .expect("checks queue order")
    );
    assert!(
        !scenario
            .store
            .outbox()
            .blocked_by_earlier(scenario.org, original.outbox.id)
            .expect("checks queue order")
    );

    let report = scenario.output.cycle().await.expect("cycle");

    assert_eq!(report.sent, 2, "{report:?}");
    let records = scenario.records();
    assert_eq!(records.len(), 2);
    assert!(records[0].body.get("quoted").is_none());
    assert_eq!(records[0].status, 200);
    assert_eq!(
        scenario
            .store
            .outbox()
            .external_id(scenario.org, original.outbox.id)
            .expect("reads original id")
            .as_deref(),
        Some("MSG-ORIGINAL-1")
    );
    let quoted = records[1]
        .quoted
        .as_ref()
        .expect("the simulator accepted the quote");
    assert_eq!(quoted["key"]["id"], "MSG-ORIGINAL-1");
    assert_eq!(
        quoted["message"]["conversation"],
        "**[Ana]**:\nfirst message"
    );
    assert_eq!(
        scenario.delivery(reply.message.id),
        Some(ReplyDelivery::Sent)
    );
}

#[tokio::test]
async fn reply_to_previous_failure_sends_without_quote_and_marks_skipped() {
    let scenario = Scenario::new(
        "reply-failed-target",
        Instance::Normal,
        vec![(400, json!({"message": "invalid number"}))],
    )
    .await;
    let original = scenario.human_message("client-orig-failed", "will fail", None);
    let reply = scenario.human_message("client-reply-failed", "answer", Some(original.message.id));

    let report = scenario.output.cycle().await.expect("cycle");

    assert_eq!(report.permanent_failures, 1, "{report:?}");
    assert_eq!(report.sent, 1, "{report:?}");
    assert_eq!(scenario.state(&original.outbox).state, OutboxState::Failed);
    assert_eq!(scenario.state(&reply.outbox).state, OutboxState::Sent);
    let records = scenario.records();
    assert_eq!(records.len(), 2);
    assert_eq!(records[1].status, 200);
    assert!(records[1].quoted.is_none());
    assert!(records[1].body.get("quoted").is_none());
    assert_eq!(
        scenario.delivery(reply.message.id),
        Some(ReplyDelivery::Skipped)
    );
    let updated = scenario.message_updated_payloads(reply.message.id);
    assert_eq!(
        updated,
        vec![json!({"message_id": reply.message.id.to_string()})]
    );
}

#[tokio::test]
async fn transient_failure_retry_resolves_the_quote_again() {
    let scenario = Scenario::new(
        "reply-retry",
        Instance::Normal,
        vec![(500, json!({"message": "unavailable"}))],
    )
    .await;
    let target = scenario.customer_message("WA-TARGET-RETRY", "customer original");
    let reply = scenario.human_message("client-reply-retry", "answer", Some(target));

    let first = scenario.output.cycle().await.expect("first cycle");

    assert_eq!(first.transient_failures, 1, "{first:?}");
    assert_eq!(scenario.state(&reply.outbox).state, OutboxState::Sending);
    assert_eq!(
        scenario.delivery(reply.message.id),
        Some(ReplyDelivery::Pending)
    );
    assert!(
        scenario
            .message_updated_payloads(reply.message.id)
            .is_empty()
    );
    let records = scenario.records();
    assert_eq!(records.len(), 1);
    assert!(records[0].quoted.is_some());

    tokio::time::sleep(Duration::from_millis(30)).await;
    let second = scenario.output.cycle().await.expect("second cycle");

    assert_eq!(second.sent, 1, "{second:?}");
    assert_eq!(scenario.state(&reply.outbox).state, OutboxState::Sent);
    assert_eq!(
        scenario.delivery(reply.message.id),
        Some(ReplyDelivery::Sent)
    );
    let records = scenario.records();
    assert_eq!(records.len(), 2);
    let quoted = records[1]
        .quoted
        .as_ref()
        .expect("the retry keeps the quote");
    assert_eq!(quoted["key"]["id"], "WA-TARGET-RETRY");
    assert_eq!(quoted["message"]["conversation"], "customer original");
    assert_eq!(
        scenario.message_updated_payloads(reply.message.id),
        vec![json!({"message_id": reply.message.id.to_string()})]
    );
}

#[tokio::test]
async fn item_left_sending_by_a_crash_still_quotes_on_retry() {
    let scenario = Scenario::new("reply-crash", Instance::Normal, vec![]).await;
    let target = scenario.customer_message("WA-TARGET-CRASH", "customer original");
    let reply = scenario.human_message("client-reply-crash", "answer", Some(target));
    scenario
        .store
        .outbox()
        .start_send(scenario.org, reply.outbox.id)
        .expect("marks the item as sending");
    assert_eq!(
        scenario.delivery(reply.message.id),
        Some(ReplyDelivery::Pending)
    );

    let report = scenario.output.cycle().await.expect("cycle");

    assert_eq!(report.sent, 1, "{report:?}");
    let records = scenario.records();
    let quoted = records[0]
        .quoted
        .as_ref()
        .expect("the retry keeps the quote");
    assert_eq!(quoted["key"]["id"], "WA-TARGET-CRASH");
    assert_eq!(
        scenario.delivery(reply.message.id),
        Some(ReplyDelivery::Sent)
    );
}

#[tokio::test]
async fn split_text_parts_only_the_first_carries_the_quote() {
    let scenario = Scenario::new("reply-split", Instance::Normal, vec![]).await;
    let target = scenario.customer_message("WA-TARGET-SPLIT", "customer original");
    let reply = scenario.human_message("client-reply-split", "first part", Some(target));
    let (_, second) = scenario
        .store
        .outbox()
        .enqueue(
            scenario.org,
            NewOutboxItem {
                conversation_id: scenario.wa_conversation,
                turn_id: reply.outbox.turn_id,
                seq: reply.outbox.seq + 1,
                kind: "text".to_owned(),
                content_json: json!({"text": "second part"}).to_string(),
            },
        )
        .expect("queues the second part");

    let report = scenario.output.cycle().await.expect("cycle");

    assert_eq!(report.sent, 2, "{report:?}");
    assert_eq!(scenario.state(&reply.outbox).state, OutboxState::Sent);
    assert_eq!(scenario.state(&second).state, OutboxState::Sent);
    let records = scenario.records();
    assert_eq!(records.len(), 2);
    let quoted = records[0].quoted.as_ref().expect("the first part quotes");
    assert_eq!(quoted["key"]["id"], "WA-TARGET-SPLIT");
    assert!(records[1].quoted.is_none());
    assert!(records[1].body.get("quoted").is_none());
    assert!(
        records[1].body["text"]
            .as_str()
            .is_some_and(|text| text.contains("second part"))
    );
    assert_eq!(
        scenario.delivery(reply.message.id),
        Some(ReplyDelivery::Sent)
    );
    assert_eq!(
        scenario.message_updated_payloads(reply.message.id),
        vec![json!({"message_id": reply.message.id.to_string()})]
    );
}

#[tokio::test]
async fn text_reply_quotes_each_media_kind_from_the_queue() {
    struct Case {
        kind: &'static str,
        name: &'static str,
        mime: &'static str,
        message_key: &'static str,
    }
    let cases = [
        Case {
            kind: "text",
            name: "",
            mime: "",
            message_key: "conversation",
        },
        Case {
            kind: "image",
            name: "photo.png",
            mime: "image/png",
            message_key: "imageMessage",
        },
        Case {
            kind: "video",
            name: "clip.mp4",
            mime: "video/mp4",
            message_key: "videoMessage",
        },
        Case {
            kind: "audio",
            name: "voice.ogg",
            mime: "audio/ogg",
            message_key: "audioMessage",
        },
        Case {
            kind: "document",
            name: "manual.pdf",
            mime: "application/pdf",
            message_key: "documentMessage",
        },
        Case {
            kind: "sticker",
            name: "sticker.webp",
            mime: "image/webp",
            message_key: "stickerMessage",
        },
    ];
    for case in cases {
        let scenario =
            Scenario::new(&format!("quote-{}", case.kind), Instance::Normal, vec![]).await;
        let original = if case.kind == "text" {
            scenario.human_message("orig-text", "local text", None)
        } else {
            let original = scenario.human_file(
                &format!("orig-{}", case.kind),
                case.name,
                case.mime,
                b"opaque media bytes",
                "original caption",
                None,
            );
            if case.kind == "sticker" {
                scenario.set_attachment_kind(original.message.id, "sticker");
            }
            original
        };
        let reply = scenario.human_message(
            &format!("reply-{}", case.kind),
            "the answer",
            Some(original.message.id),
        );

        let report = scenario.output.cycle().await.expect("cycle");

        assert_eq!(report.sent, 2, "{}: {report:?}", case.kind);
        let records = scenario.records();
        assert_eq!(records.len(), 2, "{}", case.kind);
        assert_eq!(records[0].status, 200, "{}", case.kind);
        assert!(records[0].quoted.is_none(), "{}", case.kind);
        assert_eq!(records[1].status, 200, "{}", case.kind);
        let quoted = records[1]
            .quoted
            .as_ref()
            .unwrap_or_else(|| panic!("{}: the reply must quote", case.kind));
        assert_eq!(quoted["key"]["id"], "MSG-SAIDA-1", "{}", case.kind);
        assert!(
            quoted["message"].get(case.message_key).is_some(),
            "{}: expected {} in {quoted}",
            case.kind,
            case.message_key
        );
        assert_eq!(
            scenario.delivery(reply.message.id),
            Some(ReplyDelivery::Sent),
            "{}",
            case.kind
        );
    }
}

#[tokio::test]
async fn file_reply_sends_the_quote_in_multipart_for_each_media_type() {
    let scenario = Scenario::new("reply-media-out", Instance::Normal, vec![]).await;
    let target = scenario.customer_message("WA-TARGET-MEDIA-OUT", "customer original");
    let cases = [
        ("img", "photo.png", "image/png", b"not-a-png".as_slice()),
        ("vid", "clip.mp4", "video/mp4", b"mp4-bytes".as_slice()),
        ("aud", "voice.ogg", "audio/ogg", b"ogg-bytes".as_slice()),
        (
            "doc",
            "manual.pdf",
            "application/pdf",
            b"%PDF-1.4 test".as_slice(),
        ),
        (
            "sticker",
            "sticker.webp",
            "image/webp",
            b"webp-bytes".as_slice(),
        ),
    ];
    let mut replies = Vec::new();
    for (index, (label, name, mime, bytes)) in cases.iter().enumerate() {
        replies.push((
            *name,
            scenario.human_file(
                &format!("reply-file-{index}"),
                name,
                mime,
                bytes,
                &format!("caption {label}"),
                Some(target),
            ),
        ));
    }

    let report = scenario.output.cycle().await.expect("cycle");

    assert_eq!(report.sent, cases.len() as u32, "{report:?}");
    let records = scenario.records();
    assert_eq!(records.len(), cases.len());
    for (name, reply) in &replies {
        let record = records
            .iter()
            .find(|record| record.body["fileName"] == *name)
            .unwrap_or_else(|| panic!("missing send for {name}"));
        assert_eq!(record.status, 200, "{name}");
        let quoted = record
            .quoted
            .as_ref()
            .unwrap_or_else(|| panic!("{name}: the multipart reply must quote"));
        assert_eq!(quoted["key"]["id"], "WA-TARGET-MEDIA-OUT", "{name}");
        assert_eq!(
            quoted["message"]["conversation"], "customer original",
            "{name}"
        );
        assert!(record.body.get("quoted").is_none(), "{name}");
        let keys: Vec<&String> = record
            .body
            .as_object()
            .expect("multipart fields")
            .keys()
            .collect();
        assert!(
            keys.iter()
                .all(|key| !key.to_ascii_lowercase().contains("fromme")),
            "{name}: {keys:?}"
        );
        assert_eq!(
            record.body["quoted[key][id]"], "WA-TARGET-MEDIA-OUT",
            "{name}"
        );
        assert_eq!(
            record.body["quoted[key][remoteJid]"],
            format!("{PHONE}@s.whatsapp.net"),
            "{name}"
        );
        assert_eq!(
            record.body["quoted[key][participant]"],
            format!("{PHONE}@s.whatsapp.net"),
            "{name}"
        );
        assert_eq!(
            record.body["quoted[message][conversation]"], "customer original",
            "{name}"
        );
        assert_eq!(
            scenario.delivery(reply.message.id),
            Some(ReplyDelivery::Sent),
            "{name}"
        );
    }
}

#[tokio::test]
async fn send_without_reply_keeps_the_same_body() {
    let scenario = Scenario::new("plain-body", Instance::Normal, vec![]).await;
    scenario.text("plain message");

    scenario.output.cycle().await.expect("cycle");

    let records = scenario.records();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].status, 200);
    assert_eq!(
        records[0].body,
        json!({"number": PHONE, "text": "plain message"})
    );
}

#[tokio::test]
async fn reconcile_webhooks_uses_resolver_base_url_and_reregisters_on_change() {
    captured_logs();
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let folder = std::env::temp_dir().join(format!(
        "poph-saida-wa-reconcile-{}-{stamp}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(folder.join("dados")).expect("data folder");
    let mut config = HarnessConfig::default();
    config.data.directory = folder.join("dados");
    config.validate().expect("valid configuration");
    let store = Arc::new(Store::open(&config).expect("opens the database"));
    let org = store
        .orgs()
        .create(NewOrg {
            name: "Reconcile Store".to_owned(),
            slug: "loja-reconcile".to_owned(),
            config_json: String::new(),
        })
        .expect("creates the org")
        .id;
    let agent = store
        .agents()
        .create(
            org,
            NewAgent {
                name: "Reconcile Attendant".to_owned(),
                slug: "atendente-reconcile".to_owned(),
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
    let effective = format!("poph-{}", integration.to_string().replace('-', ""));

    #[derive(Clone)]
    struct FakeWebhook {
        calls: Arc<Mutex<Vec<(String, Value)>>>,
    }
    async fn capture_webhook(
        State(fake): State<FakeWebhook>,
        Path(instance): Path<String>,
        Json(body): Json<Value>,
    ) -> (StatusCode, Json<Value>) {
        fake.calls.lock().unwrap().push((instance, body));
        (StatusCode::OK, Json(json!({"ok": true})))
    }
    let calls: Arc<Mutex<Vec<(String, Value)>>> = Arc::new(Mutex::new(Vec::new()));
    let router = Router::new()
        .route("/webhook/set/{instance}", post(capture_webhook))
        .with_state(FakeWebhook {
            calls: Arc::clone(&calls),
        });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port of the fake Evolution");
    let address = listener.local_addr().expect("fake Evolution address");
    let evo_task = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let url = format!("http://{address}");

    let cipher = poph_server::cipher::CipherKey::derive("wa05-reconcile-test").expect("cipher key");
    let make_resolver = |base: &str| {
        WhatsAppResolver::new(
            Arc::clone(&store),
            Vec::new(),
            Some(Arc::new(
                EvolutionRuntime::new(url.clone(), Secret::new(KEY.to_owned()))
                    .expect("Evolution runtime"),
            )),
            Some(Arc::new(cipher.clone())),
            Some(base.to_owned()),
        )
    };

    let first =
        poph_server::evolution::reconcile_webhooks(&make_resolver("https://harness.test")).await;
    assert_eq!(first.registered, 1, "{first:?}");
    assert_eq!(first.failed, 0, "{first:?}");
    {
        let captured = calls.lock().unwrap().clone();
        assert_eq!(captured.len(), 1, "one webhook registration");
        assert_eq!(captured[0].0, effective);
        let webhook_url = captured[0].1["webhook"]["url"]
            .as_str()
            .expect("webhook url in the registration");
        assert_eq!(
            webhook_url,
            format!("https://harness.test/webhook/evolution/{org}/{effective}")
        );
    }

    let second =
        poph_server::evolution::reconcile_webhooks(&make_resolver("https://new-address.test"))
            .await;
    assert_eq!(second.registered, 1, "{second:?}");
    assert_eq!(second.failed, 0, "{second:?}");
    {
        let captured = calls.lock().unwrap().clone();
        assert_eq!(captured.len(), 2, "the new base URL registered again");
        assert_eq!(captured[1].0, effective);
        let webhook_url = captured[1].1["webhook"]["url"]
            .as_str()
            .expect("webhook url in the registration");
        assert_eq!(
            webhook_url,
            format!("https://new-address.test/webhook/evolution/{org}/{effective}")
        );
    }

    evo_task.abort();
    let _ = fs::remove_dir_all(&folder);
}
