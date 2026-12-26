use crate::common::evolution_multipart;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use axum::Json;
use axum::Router;
use axum::extract::{Path as AxumPath, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use base64::Engine as _;
use evolution_multipart::{SendOutcome, evolution_body, owner_phone_body, simulate_send};
use futures::StreamExt;
use poph_agent::Backoff;
use poph_evolution::{ATTACHMENT_CAP, ConfigEvolution, EvolutionClient, SECRET_HEADER};
use poph_files::FileConfig;
use poph_files::vision_image::prepare_on_white;
use poph_server::ServerState;
use poph_server::evolution::EvolutionChannel;
use poph_server::whatsapp_output::{
    CONFIRMATION_WINDOW, UNCONFIRMED_REASON, WhatsAppOutput, WhatsAppOutputOptions,
};
use poph_store::{
    HumanMessage, HumanMessageOutcome, NewAgent, NewAttachmentFile, NewChannelInboxItem,
    NewConversation, NewHumanFile, NewOrg, NewOutboxItem, OutboxItem, OutboxLane, OutboxState,
    ReplyDelivery, Store, awaits_confirmation,
};
use poph_types::{
    AgentId, ConversationId, HarnessConfig, IntegrationId, MessageId, OrgId, Secret, TurnId,
};
use reqwest::Client;
use serde_json::{Value, json};
use tokio::sync::Notify;

const KEY: &str = "chave-evo-midia-saida";
const SECRET: &str = "segredo-webhook-midia-saida";
const INSTANCE: &str = "loja";
const OWNER_JID: &str = "5511000000002@s.whatsapp.net";
const PHONE: &str = "5511999990100";

const TRANSPARENT_PNG_BASE64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

#[derive(Clone)]
struct Gate {
    entered: Arc<Notify>,
    release: Arc<Notify>,
}

impl Gate {
    fn new() -> Self {
        Self {
            entered: Arc::new(Notify::new()),
            release: Arc::new(Notify::new()),
        }
    }
}

#[derive(Debug, Clone)]
struct SendRecord {
    route: String,
    content_type: String,
    status: u16,
    quoted: Option<Value>,
    body: Value,
}

#[derive(Clone)]
struct FakeEvolution {
    sends: Arc<Mutex<Vec<SendRecord>>>,
    gate: Option<Gate>,
}

async fn fetch_instances() -> Json<Value> {
    Json(owner_phone_body(INSTANCE, OWNER_JID))
}

async fn evolution_handler(
    State(fake): State<FakeEvolution>,
    AxumPath((route, _instance)): AxumPath<(String, String)>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> (StatusCode, Json<Value>) {
    const COLLECT_LIMIT: usize = 4 * 1024 * 1024;
    let mut collected = Vec::new();
    let mut stream = request.into_body().into_data_stream();
    while let Some(chunk) = stream.next().await {
        if let Ok(chunk) = chunk
            && collected.len() < COLLECT_LIMIT
        {
            let take = chunk.len().min(COLLECT_LIMIT - collected.len());
            collected.extend_from_slice(&chunk[..take]);
        }
    }
    let body = if collected.len() < COLLECT_LIMIT {
        evolution_body(&headers, &collected)
    } else {
        Value::Null
    };
    let outcome = if collected.len() < COLLECT_LIMIT {
        simulate_send(&headers, &collected)
    } else {
        SendOutcome::WithoutQuote
    };
    let content_type = headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let position = {
        let mut sends = fake
            .sends
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        sends.push(SendRecord {
            route: route.clone(),
            content_type,
            status: outcome.status(),
            quoted: outcome.quoted().cloned(),
            body,
        });
        sends.len()
    };
    if let SendOutcome::Rejected { status, reason } = outcome {
        return (
            StatusCode::from_u16(status).expect("rejected status"),
            Json(json!({"message": reason})),
        );
    }
    if route == "sendMedia"
        && let Some(gate) = fake.gate.clone()
    {
        gate.entered.notify_one();
        gate.release.notified().await;
    }
    (
        StatusCode::OK,
        Json(json!({"key": {"id": format!("MSG-MEDIA-{position}")}})),
    )
}

async fn start_fake_evolution(
    gate: Option<Gate>,
) -> (String, FakeEvolution, tokio::task::JoinHandle<()>) {
    let fake = FakeEvolution {
        sends: Arc::new(Mutex::new(Vec::new())),
        gate,
    };
    let router = Router::new()
        .route("/message/{route}/{instance}", post(evolution_handler))
        .route("/instance/fetchInstances", get(fetch_instances))
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral fake Evolution port");
    let address = listener.local_addr().expect("fake Evolution address");
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{address}"), fake, task)
}

struct Harness {
    folder: PathBuf,
    blobs: PathBuf,
    config: HarnessConfig,
    store: Arc<Store>,
    org: OrgId,
    agent: AgentId,
    channels: Vec<EvolutionChannel>,
    fake: FakeEvolution,
    gate: Option<Gate>,
    output: Arc<WhatsAppOutput>,
    evo_task: tokio::task::JoinHandle<()>,
}

impl Drop for Harness {
    fn drop(&mut self) {
        self.evo_task.abort();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Harness {
    async fn new(
        label: &str,
        attachment_timeout: Duration,
        confirmation_window: Duration,
        with_gate: bool,
        with_extractor: bool,
    ) -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        let folder = std::env::temp_dir().join(format!(
            "poph-media-output-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("data")).expect("data folder");
        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("data");
        config.validate().expect("valid configuration");
        let blobs = config.blobs();
        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let org = store
            .orgs()
            .create(NewOrg {
                name: "Media Output Org".to_owned(),
                slug: format!("media-output-{label}"),
                config_json: String::new(),
            })
            .expect("creates the org")
            .id;
        let agent: AgentId = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Attendant".to_owned(),
                    slug: "attendant".to_owned(),
                    ..NewAgent::default()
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
        let gate = with_gate.then(Gate::new);
        let (url, fake, evo_task) = start_fake_evolution(gate.clone()).await;
        let client = EvolutionClient::new(
            ConfigEvolution::new(url, INSTANCE, Secret::new(KEY.to_owned()))
                .expect("fake Evolution configuration")
                .with_attachment_timeout(attachment_timeout)
                .with_retry_delay(Duration::ZERO),
        )
        .expect("fake Evolution client");
        let channels = vec![EvolutionChannel {
            org,
            instance: INSTANCE.to_owned(),
            integration,
            secret: Some(Secret::new(SECRET.to_owned())),
            client: Some(client),
            attachment_limit: ATTACHMENT_CAP,
        }];
        let files = with_extractor.then(|| {
            let mut files = FileConfig::default(&blobs);
            files.extractor_path = Some(real_extractor_path());
            files
        });
        let options = WhatsAppOutputOptions {
            backoff: Backoff {
                base: Duration::from_millis(1),
                factor: 2,
                cap: Duration::from_millis(5),
            },
            confirmation_window,
            files,
            ..WhatsAppOutputOptions::default()
        };
        let output = Arc::new(WhatsAppOutput::new(
            Arc::clone(&store),
            &channels,
            blobs.clone(),
            options,
        ));
        Self {
            folder,
            blobs,
            config,
            store,
            org,
            agent,
            channels,
            fake,
            gate,
            output,
            evo_task,
        }
    }

    fn conversation(&self, peer: &str) -> ConversationId {
        let integration = self.channels[0].integration;
        self.store
            .conversations()
            .create(
                self.org,
                NewConversation {
                    agent_id: self.agent,
                    integration_id: Some(integration),
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: None,
                },
            )
            .expect("creates the conversation")
            .id
    }

    fn enqueue(
        &self,
        conversation: ConversationId,
        seq: u32,
        kind: &str,
        content: Value,
    ) -> OutboxItem {
        self.store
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
            .expect("enqueues the outbox item")
            .1
    }

    fn customer_message(
        &self,
        conversation: ConversationId,
        external_id: &str,
        text: &str,
    ) -> MessageId {
        let integration = self.channels[0].integration;
        let event = json!({
            "integration": integration.to_string(),
            "external_id": external_id,
            "peer": PHONE,
            "sender": null,
            "text": text,
            "attachments": [],
            "occurred_at": 1,
            "metadata": {
                "canal": "whatsapp",
                "remote_jid": format!("{PHONE}@s.whatsapp.net"),
                "from_me": false,
                "grupo": false,
                "instance": INSTANCE,
            }
        });
        let received = self
            .store
            .inbox()
            .receive_from_channel(
                self.org,
                NewChannelInboxItem {
                    integration_id: integration,
                    channel: "whatsapp".to_owned(),
                    external_id: external_id.to_owned(),
                    peer: PHONE.to_owned(),
                    event_json: event.to_string(),
                    text: text.to_owned(),
                    attachments: Vec::new(),
                    customer_name: Some("Ana".to_owned()),
                },
            )
            .expect("receives the customer message");
        assert_eq!(
            received.message.conversation_id, conversation,
            "the customer message lands in the conversation of the peer"
        );
        received.message.id
    }

    #[allow(clippy::too_many_arguments)]
    fn human_file(
        &self,
        conversation: ConversationId,
        client_message_id: &str,
        name: &str,
        mime: &str,
        bytes: &[u8],
        caption: &str,
        reply: Option<MessageId>,
    ) -> HumanMessage {
        let sha = format!(
            "{:064x}",
            bytes.len() + name.len() + client_message_id.len() + 1
        );
        let relative = format!("{}/{sha}", self.org);
        let path = self.blobs.join(&relative);
        fs::create_dir_all(path.parent().expect("blob parent")).expect("blob folder");
        fs::write(&path, bytes).expect("writes the blob");
        let outcome = self
            .store
            .messages()
            .record_human_file(
                self.org,
                conversation,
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

    fn delivery(
        &self,
        conversation: ConversationId,
        message_id: MessageId,
    ) -> Option<ReplyDelivery> {
        self.store
            .replies()
            .load_for_messages(self.org, conversation, &[message_id])
            .expect("loads the reply")
            .get(&message_id)
            .and_then(|reply| reply.delivery)
    }

    fn file_payload(
        &self,
        name: &str,
        mime: &str,
        bytes: &[u8],
        sha: &str,
        caption: Option<&str>,
    ) -> (String, Value) {
        let relative = format!("{}/{}", self.org, sha);
        let path = self.blobs.join(&relative);
        fs::create_dir_all(path.parent().expect("blob parent")).expect("blob folder");
        fs::write(&path, bytes).expect("writes the blob");
        let mut payload = json!({
            "blob_ref": relative,
            "file_id": "01a1f6a5-cd9b-7000-8000-000000000000",
            "name": name,
            "mime": mime,
            "size_bytes": bytes.len(),
            "sha256": sha,
        });
        if let Some(caption) = caption {
            payload["caption"] = Value::String(caption.to_owned());
        }
        (relative, payload)
    }

    fn state(&self, item: &OutboxItem) -> OutboxItem {
        self.store
            .outbox()
            .get(self.org, item.id)
            .expect("reads the outbox item")
    }

    fn sends(&self) -> Vec<SendRecord> {
        self.fake
            .sends
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }

    fn media_sends(&self) -> usize {
        self.sends()
            .iter()
            .filter(|send| send.route == "sendMedia")
            .count()
    }

    async fn start_server(&self) -> (String, tokio::task::JoinHandle<()>) {
        let state = ServerState::new(Arc::clone(&self.store), self.config.clone())
            .expect("server state")
            .with_evolution_channels(self.channels.clone());
        let app = poph_server::router(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral server port");
        let address = listener.local_addr().expect("server address");
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let base = format!("http://{address}");
        let client = Client::new();
        for _ in 0..250 {
            if let Ok(response) = client.get(format!("{base}/healthz")).send().await
                && response.status().is_success()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        (base, task)
    }
}

fn real_extractor_path() -> PathBuf {
    let mut candidates = Vec::new();
    if let Ok(target) = std::env::var("CARGO_TARGET_DIR") {
        candidates.push(PathBuf::from(target).join("debug").join("poph-extractor"));
    }
    if let Ok(executable) = std::env::current_exe()
        && let Some(folder) = executable.parent()
    {
        candidates.push(folder.join("poph-extractor"));
        if let Some(profile) = folder.parent() {
            candidates.push(profile.join("poph-extractor"));
        }
    }
    if let Some(manifest) = option_env!("CARGO_MANIFEST_DIR")
        && let Some(root) = Path::new(manifest).ancestors().nth(2)
    {
        candidates.push(root.join("target").join("debug").join("poph-extractor"));
    }
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .unwrap_or_else(|| {
            panic!(
                "poph-extractor binary not found; build the poph-files crate before running this test"
            )
        })
}

fn transparent_png() -> Vec<u8> {
    base64::engine::general_purpose::STANDARD
        .decode(TRANSPARENT_PNG_BASE64)
        .expect("PNG fixture")
}

fn image_event(id: &str, caption: &str) -> Value {
    json!({
        "event": "messages.upsert",
        "instance": INSTANCE,
        "apikey": KEY,
        "data": {
            "key": {
                "id": id,
                "remoteJid": format!("{PHONE}@s.whatsapp.net"),
                "fromMe": true
            },
            "messageType": "imageMessage",
            "message": {
                "imageMessage": {
                    "mimetype": "image/jpeg",
                    "fileLength": 999,
                    "caption": caption,
                    "url": "https://mmg.whatsapp.net/v/t62/fake",
                    "directPath": "/v/t62/fake",
                    "mediaKey": "fake-media-key"
                }
            },
            "messageTimestamp": 1795177000
        }
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn slow_hundred_mib_file_does_not_delay_text_of_another_conversation() {
    let h = Harness::new(
        "slow-100",
        Duration::from_secs(60),
        CONFIRMATION_WINDOW,
        true,
        false,
    )
    .await;
    let conv_media = h.conversation("5511999990101");
    let conv_text = h.conversation("5511999990102");
    let size = 100 * 1024 * 1024u64;
    let sha = "e".repeat(64);
    let relative = format!("{}/{}", h.org, sha);
    let path = h.blobs.join(&relative);
    fs::create_dir_all(path.parent().expect("blob parent")).expect("blob folder");
    let file = fs::File::create(&path).expect("creates sparse blob");
    file.set_len(size).expect("sets sparse blob size");
    drop(file);
    let file_item = h.enqueue(
        conv_media,
        0,
        "file",
        json!({
            "blob_ref": relative,
            "file_id": "01a1f6a5-cd9b-7000-8000-000000000000",
            "name": "big.pdf",
            "mime": "application/pdf",
            "size_bytes": size,
            "sha256": sha,
        }),
    );
    let media_output = Arc::clone(&h.output);
    let media_task = tokio::spawn(async move { media_output.cycle_lane(OutboxLane::Media).await });
    h.gate.as_ref().expect("gate").entered.notified().await;
    let text_item = h.enqueue(
        conv_text,
        0,
        "text",
        json!({"text": "quick reply while the file uploads"}),
    );
    let started = Instant::now();
    let report = h
        .output
        .cycle_lane(OutboxLane::Text)
        .await
        .expect("text cycle");
    let elapsed = started.elapsed();
    assert_eq!(report.sent, 1, "{report:?}");
    assert!(
        elapsed < Duration::from_secs(2),
        "text waited {elapsed:?} behind the 100 MiB send"
    );
    assert_eq!(h.state(&text_item).state, OutboxState::Sent);
    assert!(
        !media_task.is_finished(),
        "the 100 MiB send must still be in flight"
    );
    h.gate.as_ref().expect("gate").release.notify_one();
    let media_report = media_task.await.expect("media task").expect("media cycle");
    assert_eq!(media_report.sent, 1, "{media_report:?}");
    assert_eq!(h.state(&file_item).state, OutboxState::Sent);
    let sends = h.sends();
    assert_eq!(
        sends.iter().filter(|send| send.route == "sendText").count(),
        1
    );
    assert_eq!(
        sends
            .iter()
            .filter(|send| send.route == "sendMedia")
            .count(),
        1
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn text_then_attachment_in_same_conversation_keeps_order() {
    let h = Harness::new(
        "order-text-file",
        Duration::from_secs(10),
        CONFIRMATION_WINDOW,
        false,
        false,
    )
    .await;
    let conversation = h.conversation(PHONE);
    let text = h.enqueue(conversation, 0, "text", json!({"text": "first"}));
    let (_, payload) = h.file_payload(
        "manual.pdf",
        "application/pdf",
        b"%PDF-1.4\n%%EOF\n",
        &"a".repeat(64),
        None,
    );
    let file = h.enqueue(conversation, 2, "file", payload);
    let report = h.output.cycle().await.expect("cycle");
    assert_eq!(report.sent, 2, "{report:?}");
    let routes: Vec<String> = h.sends().into_iter().map(|send| send.route).collect();
    assert_eq!(routes, vec!["sendText", "sendMedia"]);
    assert_eq!(h.state(&text).state, OutboxState::Sent);
    assert_eq!(h.state(&file).state, OutboxState::Sent);
}

#[tokio::test(flavor = "multi_thread")]
async fn attachment_then_text_in_same_conversation_waits_for_order() {
    let h = Harness::new(
        "order-file-text",
        Duration::from_secs(10),
        CONFIRMATION_WINDOW,
        true,
        false,
    )
    .await;
    let conversation = h.conversation(PHONE);
    let (_, payload) = h.file_payload(
        "manual.pdf",
        "application/pdf",
        b"%PDF-1.4\n%%EOF\n",
        &"b".repeat(64),
        None,
    );
    let file = h.enqueue(conversation, 0, "file", payload);
    let media_output = Arc::clone(&h.output);
    let media_task = tokio::spawn(async move { media_output.cycle_lane(OutboxLane::Media).await });
    h.gate.as_ref().expect("gate").entered.notified().await;
    let text = h.enqueue(conversation, 1, "text", json!({"text": "after the file"}));
    let blocked = h
        .output
        .cycle_lane(OutboxLane::Text)
        .await
        .expect("blocked text cycle");
    assert_eq!(blocked.sent, 0, "{blocked:?}");
    assert_eq!(blocked.deferred, 1, "{blocked:?}");
    assert_eq!(h.state(&text).state, OutboxState::Pending);
    assert_eq!(h.state(&text).attempts, 0);
    assert!(
        h.sends().iter().all(|send| send.route == "sendMedia"),
        "the text must not overtake the attachment"
    );
    h.gate.as_ref().expect("gate").release.notify_one();
    let media_report = media_task.await.expect("media task").expect("media cycle");
    assert_eq!(media_report.sent, 1, "{media_report:?}");
    assert_eq!(h.state(&file).state, OutboxState::Sent);
    let report = h
        .output
        .cycle_lane(OutboxLane::Text)
        .await
        .expect("text cycle");
    assert_eq!(report.sent, 1, "{report:?}");
    assert_eq!(h.state(&text).state, OutboxState::Sent);
    let routes: Vec<String> = h.sends().into_iter().map(|send| send.route).collect();
    assert_eq!(routes, vec!["sendMedia", "sendText"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn late_whatsapp_confirmation_results_in_a_single_send() {
    let h = Harness::new(
        "late-confirm",
        Duration::from_millis(150),
        Duration::from_millis(400),
        true,
        false,
    )
    .await;
    let conversation = h.conversation(PHONE);
    let original = transparent_png();
    let sha = "c".repeat(64);
    let (_, payload) = h.file_payload("photo.png", "image/png", &original, &sha, Some("look here"));
    let item = h.enqueue(conversation, 0, "file", payload);
    let first = h
        .output
        .cycle_lane(OutboxLane::Media)
        .await
        .expect("media cycle");
    assert_eq!(first.deferred, 1, "{first:?}");
    let pending = h.state(&item);
    assert_eq!(pending.state, OutboxState::Sending);
    assert!(
        awaits_confirmation(pending.last_error.as_deref()),
        "{:?}",
        pending.last_error
    );
    assert_eq!(pending.attempts, 1);
    assert_eq!(h.media_sends(), 1);

    let (base, server_task) = h.start_server().await;
    let response = Client::new()
        .post(format!("{base}/webhook/evolution/{}/{}", h.org, INSTANCE))
        .header(SECRET_HEADER, SECRET)
        .json(&image_event("MSG-LATE-CONFIRM-1", "look here"))
        .send()
        .await
        .expect("webhook response");
    assert!(response.status().is_success(), "{}", response.status());
    let body: Value = response.json().await.expect("webhook body");
    assert_eq!(body["effect"], "echo", "{body}");
    let confirmed = h.state(&item);
    assert_eq!(confirmed.state, OutboxState::Sent);
    assert_eq!(
        h.store
            .outbox()
            .external_id(h.org, item.id)
            .expect("reads the external id")
            .as_deref(),
        Some("MSG-LATE-CONFIRM-1")
    );

    tokio::time::sleep(Duration::from_millis(500)).await;
    let after = h
        .output
        .cycle_lane(OutboxLane::Media)
        .await
        .expect("media cycle after the window");
    assert_eq!(after.sent, 0, "{after:?}");
    assert_eq!(after.permanent_failures, 0, "{after:?}");
    assert_eq!(h.state(&item).state, OutboxState::Sent);
    assert_eq!(h.media_sends(), 1, "the late confirmation never resends");
    h.gate.as_ref().expect("gate").release.notify_one();
    server_task.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_confirmation_fails_visibly_without_automatic_resend() {
    assert_eq!(CONFIRMATION_WINDOW, Duration::from_secs(300));
    assert_eq!(
        WhatsAppOutputOptions::default().confirmation_window,
        Duration::from_secs(300)
    );
    assert!(UNCONFIRMED_REASON.contains("not confirmed"));
    let h = Harness::new(
        "unconfirmed",
        Duration::from_millis(100),
        Duration::from_millis(200),
        true,
        false,
    )
    .await;
    let conversation = h.conversation(PHONE);
    let (_, payload) = h.file_payload(
        "manual.pdf",
        "application/pdf",
        b"%PDF-1.4\n%%EOF\n",
        &"d".repeat(64),
        None,
    );
    let item = h.enqueue(conversation, 0, "file", payload);
    let first = h
        .output
        .cycle_lane(OutboxLane::Media)
        .await
        .expect("media cycle");
    assert_eq!(first.deferred, 1, "{first:?}");
    let pending = h.state(&item);
    assert_eq!(pending.state, OutboxState::Sending);
    assert!(
        awaits_confirmation(pending.last_error.as_deref()),
        "{:?}",
        pending.last_error
    );
    assert_eq!(pending.attempts, 1);
    assert_eq!(h.media_sends(), 1);

    tokio::time::sleep(Duration::from_millis(350)).await;
    let second = h
        .output
        .cycle_lane(OutboxLane::Media)
        .await
        .expect("media cycle after the window");
    assert_eq!(second.permanent_failures, 1, "{second:?}");
    let failed = h.state(&item);
    assert_eq!(failed.state, OutboxState::Failed);
    assert_eq!(failed.last_error.as_deref(), Some(UNCONFIRMED_REASON));
    assert_eq!(failed.attempts, 1);
    assert_eq!(h.media_sends(), 1);

    let third = h
        .output
        .cycle_lane(OutboxLane::Media)
        .await
        .expect("media cycle after failure");
    assert_eq!(third.sent, 0, "{third:?}");
    assert_eq!(third.permanent_failures, 0, "{third:?}");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(h.state(&item).state, OutboxState::Failed);
    assert_eq!(
        h.media_sends(),
        1,
        "a failed send is not resent automatically"
    );
    h.gate.as_ref().expect("gate").release.notify_one();
}

#[tokio::test(flavor = "multi_thread")]
async fn transparent_png_is_composed_on_white_and_original_is_kept() {
    let h = Harness::new(
        "png-white",
        Duration::from_secs(10),
        CONFIRMATION_WINDOW,
        false,
        true,
    )
    .await;
    let conversation = h.conversation(PHONE);
    let original = transparent_png();
    let sha = "f".repeat(64);
    let (relative, payload) =
        h.file_payload("photo.png", "image/png", &original, &sha, Some("look here"));
    let blob_path = h.blobs.join(&relative);
    let item = h.enqueue(conversation, 0, "file", payload);
    let report = h
        .output
        .cycle_lane(OutboxLane::Media)
        .await
        .expect("media cycle");
    assert_eq!(report.sent, 1, "{report:?}");
    assert_eq!(h.state(&item).state, OutboxState::Sent);
    let sends = h.sends();
    let send = sends
        .iter()
        .find(|send| send.route == "sendMedia")
        .expect("media send");
    assert!(
        send.content_type.starts_with("multipart/form-data"),
        "{}",
        send.content_type
    );
    assert_eq!(send.body["mediatype"], "image");
    assert_eq!(send.body["mimetype"], "image/jpeg");
    assert_eq!(send.body["fileName"], "photo.jpg");
    let encoded = send.body["media"].as_str().expect("multipart media");
    let sent = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .expect("decodes media");
    let expected = prepare_on_white(&original)
        .expect("reference preparation")
        .bytes;
    assert_eq!(sent, expected, "the PNG is composed on white as JPEG");
    assert!(sent.starts_with(&[0xff, 0xd8]), "JPEG bytes");
    assert_ne!(sent, original);
    assert_eq!(
        fs::read(&blob_path).expect("reads original blob"),
        original,
        "the original blob is kept untouched"
    );
    let leftovers: Vec<String> = fs::read_dir(blob_path.parent().expect("org folder"))
        .expect("lists org folder")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".prepared-"))
        .collect();
    assert!(leftovers.is_empty(), "temporary files left: {leftovers:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn media_file_reply_keeps_the_quote_when_the_png_is_prepared() {
    let h = Harness::new(
        "reply-png",
        Duration::from_secs(10),
        CONFIRMATION_WINDOW,
        false,
        true,
    )
    .await;
    let conversation = h.conversation(PHONE);
    let target = h.customer_message(conversation, "WA-TARGET-PNG", "customer original");
    let original = transparent_png();
    let reply = h.human_file(
        conversation,
        "reply-png-1",
        "photo.png",
        "image/png",
        &original,
        "look here",
        Some(target),
    );

    let report = h
        .output
        .cycle_lane(OutboxLane::Media)
        .await
        .expect("media cycle");

    assert_eq!(report.sent, 1, "{report:?}");
    assert_eq!(h.state(&reply.outbox).state, OutboxState::Sent);
    let sends = h.sends();
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].route, "sendMedia");
    assert_eq!(sends[0].status, 200);
    assert!(
        sends[0].content_type.starts_with("multipart/form-data"),
        "{}",
        sends[0].content_type
    );
    let quoted = sends[0]
        .quoted
        .as_ref()
        .expect("the simulator accepted the quote");
    assert_eq!(quoted["key"]["id"], "WA-TARGET-PNG");
    assert_eq!(
        quoted["key"]["remoteJid"],
        format!("{PHONE}@s.whatsapp.net")
    );
    assert_eq!(
        quoted["key"]["participant"],
        format!("{PHONE}@s.whatsapp.net")
    );
    assert_eq!(quoted["message"]["conversation"], "customer original");
    assert_eq!(sends[0].body["fileName"], "photo.jpg");
    assert_eq!(sends[0].body["mimetype"], "image/jpeg");
    assert!(sends[0].body.get("quoted").is_none());
    assert_eq!(
        sends[0].body["quoted[key][id]"], "WA-TARGET-PNG",
        "the quote travels in nested fields"
    );
    let keys: Vec<&String> = sends[0]
        .body
        .as_object()
        .expect("multipart fields")
        .keys()
        .collect();
    assert!(
        keys.iter()
            .all(|key| !key.to_ascii_lowercase().contains("fromme")),
        "{keys:?}"
    );
    let encoded = sends[0].body["media"].as_str().expect("multipart media");
    let sent = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .expect("decodes media");
    assert!(sent.starts_with(&[0xff, 0xd8]), "JPEG bytes");
    assert_eq!(
        h.delivery(conversation, reply.message.id),
        Some(ReplyDelivery::Sent)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn media_send_without_reply_has_no_quoted_fields() {
    let h = Harness::new(
        "plain-media",
        Duration::from_secs(10),
        CONFIRMATION_WINDOW,
        false,
        false,
    )
    .await;
    let conversation = h.conversation(PHONE);
    let (_, payload) = h.file_payload(
        "manual.pdf",
        "application/pdf",
        b"%PDF-1.4\n%%EOF\n",
        &"9".repeat(64),
        None,
    );
    let item = h.enqueue(conversation, 0, "file", payload);

    let report = h
        .output
        .cycle_lane(OutboxLane::Media)
        .await
        .expect("media cycle");

    assert_eq!(report.sent, 1, "{report:?}");
    assert_eq!(h.state(&item).state, OutboxState::Sent);
    let sends = h.sends();
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].status, 200);
    assert!(sends[0].quoted.is_none());
    assert_eq!(sends[0].body["mediatype"], "document");
    assert_eq!(sends[0].body["fileName"], "manual.pdf");
    let keys: Vec<&String> = sends[0]
        .body
        .as_object()
        .expect("multipart fields")
        .keys()
        .collect();
    assert!(
        keys.iter().all(|key| !key.starts_with("quoted")),
        "plain media carries no quoted fields: {keys:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn playable_audio_goes_as_audio_multipart_and_other_formats_as_document() {
    let h = Harness::new(
        "audio-kinds",
        Duration::from_secs(10),
        CONFIRMATION_WINDOW,
        false,
        false,
    )
    .await;
    let conversation = h.conversation(PHONE);
    let ogg = vec![
        0x4f, 0x67, 0x67, 0x53, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x01, 0x00, 0x00, 0x00, 0x4f, 0x70, 0x75, 0x73, 0x48, 0x65, 0x61, 0x64,
    ];
    let cases: Vec<(&str, &str, &str, Vec<u8>)> = vec![
        (
            "note.mp3",
            "audio/mpeg",
            "audio",
            b"ID3\x04\x00\x00\x00\x00\x00\x00".to_vec(),
        ),
        (
            "note.m4a",
            "audio/mp4",
            "audio",
            b"\x00\x00\x00\x18ftypM4A \x00\x00\x02\x00".to_vec(),
        ),
        (
            "note.aac",
            "audio/aac",
            "audio",
            vec![0xff, 0xf1, 0x50, 0x80, 0x00, 0x00],
        ),
        (
            "note.amr",
            "audio/amr",
            "audio",
            b"#!AMR\n\x00\x00\x00\x00".to_vec(),
        ),
        ("voice.ogg", "audio/ogg", "audio", ogg.clone()),
        ("voice.opus", "audio/opus", "audio", ogg),
        (
            "sound.wav",
            "audio/x-wav",
            "document",
            b"RIFF\x24\x00\x00\x00WAVEfmt ".to_vec(),
        ),
        (
            "sound.flac",
            "audio/x-flac",
            "document",
            b"fLaC\x00\x00\x00\x22".to_vec(),
        ),
        (
            "sound.aiff",
            "audio/x-aiff",
            "document",
            b"FORM\x00\x00\x00\x24AIFFCOMM".to_vec(),
        ),
    ];
    let mut items = Vec::new();
    for (index, (name, mime, _, bytes)) in cases.iter().enumerate() {
        let sha = format!("{:064x}", index + 1);
        let (_, payload) = h.file_payload(name, mime, bytes, &sha, None);
        items.push(h.enqueue(conversation, index as u32, "file", payload));
    }
    let report = h.output.cycle().await.expect("cycle");
    assert_eq!(report.sent, cases.len() as u32, "{report:?}");
    for item in &items {
        assert_eq!(h.state(item).state, OutboxState::Sent);
    }
    let sends: Vec<SendRecord> = h
        .sends()
        .into_iter()
        .filter(|send| send.route == "sendMedia")
        .collect();
    assert_eq!(sends.len(), cases.len());
    for (send, (name, mime, expected_media, bytes)) in sends.iter().zip(cases.iter()) {
        assert!(
            send.content_type.starts_with("multipart/form-data"),
            "{name}: {}",
            send.content_type
        );
        assert_eq!(send.body["mediatype"], *expected_media, "{name}");
        assert_eq!(send.body["mimetype"], *mime, "{name}");
        assert_eq!(send.body["fileName"], *name, "{name}");
        let encoded = send.body["media"]
            .as_str()
            .unwrap_or_else(|| panic!("{name}: multipart media"));
        let sent = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .expect("decodes media");
        assert_eq!(&sent, bytes, "{name}");
    }
}
