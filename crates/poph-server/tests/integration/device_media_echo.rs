use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::post;
use base64::Engine as _;
use poph_agent::Backoff;
use poph_evolution::{ATTACHMENT_CAP, ConfigEvolution, EvolutionClient, SECRET_HEADER};
use poph_server::ServerState;
use poph_server::evolution::EvolutionChannel;
use poph_server::whatsapp_output::{WhatsAppOutput, WhatsAppOutputOptions, WhatsAppOutputReport};
use poph_store::{
    Direction, NewAgent, NewConversation, NewMessage, NewOrg, NewOutboxItem, Origin, Role, Store,
    StoreError,
};
use poph_types::{AgentId, ConversationId, HarnessConfig, IntegrationId, MessageId, OrgId, Secret};
use reqwest::Client;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::{Notify, oneshot};

const KEY: &str = "media-echo-evolution-key";
const SECRET: &str = "media-echo-webhook-secret";
const PHONE: &str = "5511999990000";
const PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

#[derive(Clone)]
struct SendGate {
    entered: Arc<Notify>,
    release: Arc<Notify>,
    reply_id: String,
}

async fn send_media(
    State(gate): State<SendGate>,
    Path(_instance): Path<String>,
    _body: axum::body::Bytes,
) -> Json<Value> {
    gate.entered.notify_one();
    gate.release.notified().await;
    Json(json!({"key": {"id": gate.reply_id}}))
}

async fn download_media(Path(_instance): Path<String>, Json(_body): Json<Value>) -> Json<Value> {
    Json(json!({"base64": PNG_B64, "mimetype": "image/png"}))
}

async fn start_fake_evolution(reply_id: &str) -> (String, SendGate, tokio::task::JoinHandle<()>) {
    let gate = SendGate {
        entered: Arc::new(Notify::new()),
        release: Arc::new(Notify::new()),
        reply_id: reply_id.to_owned(),
    };
    let router = Router::new()
        .route("/message/sendMedia/{instance}", post(send_media))
        .route(
            "/chat/getBase64FromMediaMessage/{instance}",
            post(download_media),
        )
        .with_state(gate.clone());
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port of the fake Evolution");
    let address = listener
        .local_addr()
        .expect("address of the fake Evolution");
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{address}"), gate, task)
}

struct Harness {
    base: String,
    client: Client,
    folder: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    conversation: ConversationId,
    message: MessageId,
    gate: SendGate,
    output: Option<WhatsAppOutput>,
    shutdown: Option<oneshot::Sender<()>>,
    evo_task: Option<tokio::task::JoinHandle<()>>,
    serve_task: Option<tokio::task::JoinHandle<()>>,
}

impl Drop for Harness {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        if let Some(task) = self.serve_task.take() {
            task.abort();
        }
        if let Some(task) = self.evo_task.take() {
            task.abort();
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Harness {
    fn start_output(
        &mut self,
    ) -> tokio::task::JoinHandle<Result<WhatsAppOutputReport, StoreError>> {
        let output = self.output.take().expect("output");
        tokio::spawn(async move { output.cycle().await })
    }

    async fn deliver(&self, body: Value) -> (StatusCode, Value) {
        let response = self
            .client
            .post(format!("{}/webhook/evolution/{}/loja", self.base, self.org))
            .header(SECRET_HEADER, SECRET)
            .json(&body)
            .send()
            .await
            .expect("webhook response");
        let status = response.status();
        let value = response.json().await.unwrap_or(Value::Null);
        (status, value)
    }

    fn count(&self, sql: &str) -> i64 {
        rusqlite::Connection::open(self.store.harness_path())
            .expect("opens the database")
            .query_row(sql, [], |row| row.get(0))
            .expect("counts")
    }

    fn attachment_ready(&self, external_id: &str) -> bool {
        let connection =
            rusqlite::Connection::open(self.store.harness_path()).expect("opens the database");
        let ready: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM attachments a
                   JOIN messages m ON m.org_id = a.org_id AND m.id = a.message_id
                  WHERE m.external_id = ?1 AND a.media_state = 'ready'
                    AND a.stored_at IS NOT NULL AND a.blob_path <> ''",
                [external_id],
                |row| row.get(0),
            )
            .unwrap_or(0);
        ready == 1
    }

    fn attachment_blob(&self, external_id: &str) -> String {
        let connection =
            rusqlite::Connection::open(self.store.harness_path()).expect("opens the database");
        connection
            .query_row(
                "SELECT a.blob_path FROM attachments a
                   JOIN messages m ON m.org_id = a.org_id AND m.id = a.message_id
                  WHERE m.external_id = ?1 LIMIT 1",
                [external_id],
                |row| row.get(0),
            )
            .expect("attachment blob path")
    }

    fn refs(&self) -> Vec<(String, String)> {
        let connection =
            rusqlite::Connection::open(self.store.harness_path()).expect("opens the database");
        let mut statement = connection
            .prepare(
                "SELECT external_id, message_id FROM message_channel_refs
                  WHERE org_id = ?1 ORDER BY external_id",
            )
            .expect("channel refs query");
        let rows = statement
            .query_map([self.org.to_string()], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("channel refs");
        rows.map(|row| row.expect("ref")).collect()
    }
}

async fn harness(label: &str, reply_id: &str, caption: Option<&str>) -> Harness {
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let folder = std::env::temp_dir().join(format!(
        "poph-device-media-{label}-{}-{stamp}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(folder.join("data")).expect("data folder");
    let mut config = HarnessConfig::default();
    config.data.directory = folder.join("data");
    config.validate().expect("valid configuration");
    let store = Arc::new(Store::open(&config).expect("opens the database"));
    let org = store
        .orgs()
        .create(NewOrg {
            name: "Media Org".to_owned(),
            slug: format!("media-{label}"),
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
    let conversation = store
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
        .expect("creates the conversation")
        .id;
    let turn = store
        .turns()
        .start(org, conversation, Some(agent))
        .expect("starts the turn")
        .id;
    let (url, gate, evo_task) = start_fake_evolution(reply_id).await;
    let channel_client = EvolutionClient::new(
        ConfigEvolution::new(url, "loja", Secret::new(KEY.to_owned()))
            .expect("fake Evolution configuration")
            .with_retry_delay(Duration::ZERO),
    )
    .expect("fake Evolution client");
    let channels = vec![EvolutionChannel {
        org,
        instance: "loja".to_owned(),
        integration,
        secret: Some(Secret::new(SECRET.to_owned())),
        client: Some(channel_client),
        attachment_limit: ATTACHMENT_CAP,
    }];
    let state = ServerState::new(Arc::clone(&store), config)
        .expect("server state")
        .with_evolution_channels(channels.clone());
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral server port");
    let address = listener.local_addr().expect("server address");
    let (shutdown, signal) = oneshot::channel();
    let serve_task = tokio::spawn(async move {
        let _ = poph_server::serve_at(listener, state, async {
            let _ = signal.await;
        })
        .await;
    });
    let base = format!("http://{address}");
    let client = Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .expect("HTTP client");
    for _ in 0..500 {
        if let Ok(response) = client.get(format!("{base}/healthz")).send().await
            && response.status().is_success()
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let blobs = folder.join("blobs");
    let blob_ref = format!("{org}/photo.bin");
    let blob_path = blobs.join(&blob_ref);
    fs::create_dir_all(blob_path.parent().expect("blob parent")).expect("blob folder");
    let bytes = b"photo-bytes".to_vec();
    fs::write(&blob_path, &bytes).expect("writes the blob");
    let mut payload = json!({
        "blob_ref": blob_ref,
        "file_id": "01a1f6a5-cd9b-7000-8000-000000000000",
        "name": "photo.png",
        "mime": "image/png",
        "size_bytes": bytes.len(),
        "sha256": "a".repeat(64),
    });
    if let Some(caption) = caption {
        payload["caption"] = Value::String(caption.to_owned());
    }
    let (message, _output) = store
        .messages()
        .write_with_output(
            org,
            NewMessage {
                conversation_id: conversation,
                direction: Direction::Outbound,
                role: Role::Assistant,
                origin: Origin::Agent,
                author_name: None,
                text: String::new(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: Some(turn),
            },
            NewOutboxItem {
                conversation_id: conversation,
                turn_id: turn,
                seq: 0,
                kind: "file".to_owned(),
                content_json: payload.to_string(),
            },
        )
        .expect("seeds the file send");
    let options = WhatsAppOutputOptions {
        backoff: Backoff {
            base: Duration::from_millis(1),
            factor: 2,
            cap: Duration::from_millis(5),
        },
        ..WhatsAppOutputOptions::default()
    };
    let output = WhatsAppOutput::new(Arc::clone(&store), &channels, blobs, options);
    Harness {
        base,
        client,
        folder,
        store,
        org,
        conversation,
        message: message.id,
        gate,
        output: Some(output),
        shutdown: Some(shutdown),
        evo_task: Some(evo_task),
        serve_task: Some(serve_task),
    }
}

fn image_event(id: &str, caption: Option<&str>) -> Value {
    let mut image = json!({
        "mimetype": "image/jpeg",
        "fileLength": 777,
        "url": "https://mmg.whatsapp.net/v/t62/fake",
        "directPath": "/v/t62/fake",
        "mediaKey": "fake-media-key"
    });
    if let Some(caption) = caption {
        image["caption"] = Value::String(caption.to_owned());
    }
    json!({
        "event": "messages.upsert",
        "instance": "loja",
        "apikey": KEY,
        "data": {
            "key": {
                "id": id,
                "remoteJid": format!("{PHONE}@s.whatsapp.net"),
                "fromMe": true
            },
            "messageType": "imageMessage",
            "message": {"imageMessage": image},
            "messageTimestamp": 1795177000
        }
    })
}

fn image_event_with_quote(id: &str, caption: Option<&str>, stanza_id: &str) -> Value {
    let mut event = image_event(id, caption);
    event["data"]["contextInfo"] = json!({
        "stanzaId": stanza_id,
        "participant": format!("{PHONE}@s.whatsapp.net"),
        "quotedMessage": {"conversation": "Original message from the customer"}
    });
    event
}

#[tokio::test(flavor = "multi_thread")]
async fn captioned_media_echo_before_confirmation_is_discarded() {
    let mut h = harness("cap-echo", "EVO-MEDIA-SEND-1", Some("**hello**")).await;
    let task = h.start_output();
    h.gate.entered.notified().await;
    let (status, body) = h
        .deliver(image_event("MSG-MEDIA-ECHO-HTTP-1", Some("*hello*")))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["effect"], "echo", "{body}");
    h.gate.release.notify_one();
    task.await.expect("output task").expect("cycle");
    assert_eq!(h.count("SELECT COUNT(*) FROM messages"), 1);
    assert_eq!(
        h.count("SELECT COUNT(*) FROM audit_log WHERE action = 'device_message'"),
        0
    );
    assert_eq!(
        h.refs(),
        vec![("EVO-MEDIA-SEND-1".to_owned(), h.message.to_string())]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn captionless_media_echo_defers_until_confirmation_and_discards() {
    let mut h = harness("cap-less-echo", "EVO-MEDIA-ECHO-2", None).await;
    let task = h.start_output();
    h.gate.entered.notified().await;
    let client = h.client.clone();
    let base = h.base.clone();
    let org = h.org;
    let webhook = tokio::spawn(async move {
        let response = client
            .post(format!("{base}/webhook/evolution/{org}/loja"))
            .header(SECRET_HEADER, SECRET)
            .json(&image_event("EVO-MEDIA-ECHO-2", None))
            .send()
            .await
            .expect("webhook response");
        let status = response.status();
        let value = response.json().await.unwrap_or(Value::Null);
        (status, value)
    });
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        h.count("SELECT COUNT(*) FROM messages"),
        1,
        "nothing recorded while the receipt is pending"
    );
    h.gate.release.notify_one();
    task.await.expect("output task").expect("cycle");
    let (status, body) = webhook.await.expect("webhook task");
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["effect"], "echo", "{body}");
    assert_eq!(h.count("SELECT COUNT(*) FROM messages"), 1);
    assert_eq!(
        h.count("SELECT COUNT(*) FROM audit_log WHERE action = 'device_message'"),
        0
    );
    assert_eq!(
        h.refs(),
        vec![("EVO-MEDIA-ECHO-2".to_owned(), h.message.to_string())]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn captionless_genuine_phone_media_defers_and_is_recorded() {
    let mut h = harness("cap-less-genuine", "EVO-MEDIA-SEND-3", None).await;
    let task = h.start_output();
    h.gate.entered.notified().await;
    let client = h.client.clone();
    let base = h.base.clone();
    let org = h.org;
    let webhook = tokio::spawn(async move {
        let response = client
            .post(format!("{base}/webhook/evolution/{org}/loja"))
            .header(SECRET_HEADER, SECRET)
            .json(&image_event("MSG-PHONE-MEDIA-3", None))
            .send()
            .await
            .expect("webhook response");
        let status = response.status();
        let value = response.json().await.unwrap_or(Value::Null);
        (status, value)
    });
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        h.count("SELECT COUNT(*) FROM messages"),
        1,
        "nothing recorded while the receipt is pending"
    );
    h.gate.release.notify_one();
    task.await.expect("output task").expect("cycle");
    let (status, body) = webhook.await.expect("webhook task");
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["effect"], "device", "{body}");
    assert_eq!(body["situation"], "new", "{body}");
    assert_eq!(h.count("SELECT COUNT(*) FROM messages"), 2);
    assert_eq!(
        h.count(
            "SELECT COUNT(*) FROM messages WHERE external_id = 'MSG-PHONE-MEDIA-3'
               AND origin = 'device' AND direction = 'out' AND turn_id IS NULL"
        ),
        1
    );
    assert_eq!(
        h.count("SELECT COUNT(*) FROM audit_log WHERE action = 'device_takeover'"),
        1
    );
    assert_eq!(
        h.count("SELECT COUNT(*) FROM audit_log WHERE action = 'device_message'"),
        0
    );
    assert_eq!(
        h.count("SELECT COUNT(*) FROM conversations WHERE status = 'transferred'"),
        1
    );
    let refs = h.refs();
    assert!(refs.contains(&("EVO-MEDIA-SEND-3".to_owned(), h.message.to_string())));
    assert!(
        refs.iter()
            .any(|(external, _)| external == "MSG-PHONE-MEDIA-3")
    );
    let _ = h.conversation;
}

#[tokio::test(flavor = "multi_thread")]
async fn genuine_phone_media_is_stored_once_without_duplicating_console_send() {
    let mut h = harness("device-file-console-send", "EVO-MEDIA-SEND-9", None).await;
    let task = h.start_output();
    h.gate.entered.notified().await;
    let client = h.client.clone();
    let base = h.base.clone();
    let org = h.org;
    let webhook = tokio::spawn(async move {
        let response = client
            .post(format!("{base}/webhook/evolution/{org}/loja"))
            .header(SECRET_HEADER, SECRET)
            .json(&image_event("MSG-PHONE-FILE-9", None))
            .send()
            .await
            .expect("webhook response");
        let status = response.status();
        let value = response.json().await.unwrap_or(Value::Null);
        (status, value)
    });
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(h.count("SELECT COUNT(*) FROM messages"), 1);
    h.gate.release.notify_one();
    task.await.expect("output task").expect("cycle");
    let (status, body) = webhook.await.expect("webhook task");
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["effect"], "device", "{body}");
    assert_eq!(body["situation"], "new", "{body}");
    assert_eq!(h.count("SELECT COUNT(*) FROM messages"), 2);
    assert_eq!(
        h.count("SELECT COUNT(*) FROM messages WHERE origin = 'agent' AND direction = 'out'"),
        1
    );
    assert_eq!(
        h.count(
            "SELECT COUNT(*) FROM messages WHERE external_id = 'MSG-PHONE-FILE-9'
               AND origin = 'device' AND direction = 'out' AND turn_id IS NULL"
        ),
        1
    );
    assert_eq!(
        h.count("SELECT COUNT(*) FROM conversations WHERE status = 'transferred'"),
        1
    );
    for _ in 0..300 {
        if h.attachment_ready("MSG-PHONE-FILE-9") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        h.attachment_ready("MSG-PHONE-FILE-9"),
        "device media attachment did not become ready"
    );
    let blob = h
        .folder
        .join("data")
        .join("blobs")
        .join(h.attachment_blob("MSG-PHONE-FILE-9"));
    let expected = base64::engine::general_purpose::STANDARD
        .decode(PNG_B64)
        .expect("PNG fixture");
    assert_eq!(fs::read(&blob).expect("stored blob"), expected);
    assert_eq!(
        h.count("SELECT COUNT(*) FROM outbox WHERE state = 'sent'"),
        1
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn media_echo_with_reply_creates_no_citation() {
    let mut h = harness("echo-reply", "EVO-MEDIA-SEND-RPL-1", Some("**hello**")).await;
    let task = h.start_output();
    h.gate.entered.notified().await;
    for attempt in ["MSG-MEDIA-ECHO-RPL-1", "MSG-MEDIA-ECHO-RPL-1-DUP"] {
        let (status, body) = h
            .deliver(image_event_with_quote(
                attempt,
                Some("*hello*"),
                "EXT-ECHO-QUOTED-1",
            ))
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["effect"], "echo", "{body}");
    }
    h.gate.release.notify_one();
    task.await.expect("output task").expect("cycle");
    assert_eq!(h.count("SELECT COUNT(*) FROM messages"), 1);
    assert_eq!(
        h.count("SELECT COUNT(*) FROM message_replies"),
        0,
        "the echo of our own sending stores no citation"
    );
    assert_eq!(
        h.refs(),
        vec![("EVO-MEDIA-SEND-RPL-1".to_owned(), h.message.to_string())]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn genuine_phone_media_with_reply_stores_citation() {
    let mut h = harness("phone-reply", "EVO-MEDIA-SEND-RPL-2", None).await;
    let task = h.start_output();
    h.gate.entered.notified().await;
    let client = h.client.clone();
    let base = h.base.clone();
    let org = h.org;
    let webhook = tokio::spawn(async move {
        let response = client
            .post(format!("{base}/webhook/evolution/{org}/loja"))
            .header(SECRET_HEADER, SECRET)
            .json(&image_event_with_quote(
                "MSG-PHONE-MEDIA-RPL-2",
                None,
                "EXT-MEDIA-QUOTED-2",
            ))
            .send()
            .await
            .expect("webhook response");
        let status = response.status();
        let value = response.json().await.unwrap_or(Value::Null);
        (status, value)
    });
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(h.count("SELECT COUNT(*) FROM messages"), 1);
    h.gate.release.notify_one();
    task.await.expect("output task").expect("cycle");
    let (status, body) = webhook.await.expect("webhook task");
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["effect"], "device", "{body}");
    assert_eq!(body["situation"], "new", "{body}");
    assert_eq!(h.count("SELECT COUNT(*) FROM messages"), 2);
    assert_eq!(
        h.count("SELECT COUNT(*) FROM message_replies"),
        1,
        "the genuine phone reply stores its citation"
    );
    let connection =
        rusqlite::Connection::open(h.store.harness_path()).expect("opens the database");
    let (quoted_external_id, scope, author_kind, author_id, kind, text): (
        Option<String>,
        String,
        String,
        Option<String>,
        String,
        String,
    ) = connection
        .query_row(
            "SELECT r.quoted_external_id, r.scope, r.author_kind, r.author_id, r.kind, r.text
               FROM message_replies r
               JOIN messages m ON m.org_id = r.org_id AND m.id = r.message_id
              WHERE m.external_id = 'MSG-PHONE-MEDIA-RPL-2'",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )
        .expect("reads the device media reply");
    assert_eq!(quoted_external_id.as_deref(), Some("EXT-MEDIA-QUOTED-2"));
    assert_eq!(scope, "conversation");
    assert_eq!(author_kind, "contact");
    assert_eq!(author_id.as_deref(), Some(PHONE));
    assert_eq!(kind, "text");
    assert_eq!(text, "Original message from the customer");
    let _ = h.conversation;
}
