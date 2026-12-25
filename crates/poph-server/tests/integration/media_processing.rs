use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::post;
use axum::{Json, Router};
use poph_agent::actors::{ActorOptions, Actors};
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::entry_output::{Flow, FlowOptions, InputEvent};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsFlow, MetricsMemory, MetricsTurn};
use poph_agent::turn::{TurnEngine, TurnOptions, TurnProcessor};
use poph_core::llm::{
    FakeProvider, FinishReason, LlmEvent, LlmProvider, Message as LlmMessage, Part, Request,
    Script, Usage,
};
use poph_core::transcription::TranscriptionClient;
use poph_files::FileConfig;
use poph_server::ServerState;
use poph_server::media_process;
use poph_server::turn_input::{MEDIA_WAIT_MS, dispatch_once};
use poph_store::{
    Direction, DownloadedMedia, EVENT_MESSAGE_UPDATED, IntegrationOwner, MediaWorkKind, NewAgent,
    NewChannelAttachment, NewConversation, NewInboxItem, NewMessage, NewOrg, Origin, Page, Role,
    Store, TurnState,
};
use poph_types::config::TranscriptionConfig;
use poph_types::{
    AgentId, AttachmentId, ConversationId, HarnessConfig, IntegrationId, MessageId, OrgId, Secret,
};
use serde_json::{Value, json};
use tokio::sync::Notify;
use tokio::task::JoinHandle;

const EXTRACTION_LIMIT: usize = 60_000;

static SCENARIO_SEQUENCE: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone)]
struct Hold {
    entered: Arc<Notify>,
    release: Arc<Notify>,
}

#[derive(Clone)]
struct FakeTranscription {
    calls: Arc<AtomicUsize>,
    active: Arc<AtomicUsize>,
    max_active: Arc<AtomicUsize>,
    responses: Arc<Mutex<VecDeque<(u16, Value)>>>,
    bodies: Arc<Mutex<Vec<Value>>>,
    delay: Arc<Mutex<Option<Duration>>>,
    hold: Arc<Mutex<Option<Hold>>>,
}

impl FakeTranscription {
    fn new() -> Self {
        Self {
            calls: Arc::new(AtomicUsize::new(0)),
            active: Arc::new(AtomicUsize::new(0)),
            max_active: Arc::new(AtomicUsize::new(0)),
            responses: Arc::new(Mutex::new(VecDeque::new())),
            bodies: Arc::new(Mutex::new(Vec::new())),
            delay: Arc::new(Mutex::new(None)),
            hold: Arc::new(Mutex::new(None)),
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn respond(&self, status: u16, body: Value) {
        let mut responses = self.responses.lock().unwrap();
        responses.clear();
        responses.push_back((status, body));
    }

    fn respond_sequence(&self, sequence: Vec<(u16, Value)>) {
        let mut responses = self.responses.lock().unwrap();
        responses.clear();
        responses.extend(sequence);
    }

    fn set_delay(&self, delay: Duration) {
        *self.delay.lock().unwrap() = Some(delay);
    }

    fn hold_next(&self) -> Hold {
        let hold = Hold {
            entered: Arc::new(Notify::new()),
            release: Arc::new(Notify::new()),
        };
        *self.hold.lock().unwrap() = Some(hold.clone());
        hold
    }
}

async fn transcription_handler(
    State(fake): State<FakeTranscription>,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    let active = fake.active.fetch_add(1, Ordering::SeqCst) + 1;
    if active > fake.max_active.load(Ordering::SeqCst) {
        fake.max_active.store(active, Ordering::SeqCst);
    }
    fake.calls.fetch_add(1, Ordering::SeqCst);
    fake.bodies.lock().unwrap().push(body);
    let hold = fake.hold.lock().unwrap().take();
    if let Some(hold) = hold {
        hold.entered.notify_one();
        hold.release.notified().await;
    }
    let delay = *fake.delay.lock().unwrap();
    if let Some(delay) = delay {
        tokio::time::sleep(delay).await;
    }
    let (status, response) = {
        let mut responses = fake.responses.lock().unwrap();
        if responses.is_empty() {
            (
                200,
                json!({"text":"transcribed speech","language":"pt","seconds":4.0,"cost_micros":42}),
            )
        } else if responses.len() == 1 {
            responses.front().cloned().unwrap_or_default()
        } else {
            responses.pop_front().unwrap_or_default()
        }
    };
    fake.active.fetch_sub(1, Ordering::SeqCst);
    let code = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (code, Json(response))
}

struct Scenario {
    folder: PathBuf,
    blobs: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    agent: AgentId,
    integration: IntegrationId,
    conversation: ConversationId,
    clock: Arc<AtomicI64>,
    config: HarnessConfig,
    files: FileConfig,
    fake: FakeTranscription,
    server_task: JoinHandle<()>,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        let n = SCENARIO_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "poph-media-process-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("dados")).expect("creates the data folder");
        let fake = FakeTranscription::new();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("binds the fake transcription server");
        let address = listener.local_addr().expect("fake address");
        let app = Router::new()
            .route("/audio/transcriptions", post(transcription_handler))
            .layer(DefaultBodyLimit::max(64 * 1024 * 1024))
            .with_state(fake.clone());
        let server_task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let clock = Arc::new(AtomicI64::new(1_795_130_160_000));
        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("dados");
        config.transcription = Some(TranscriptionConfig {
            url_base: format!("http://{address}"),
            key_env: "POPH_TEST_TRANSCRIPTION_KEY".to_owned(),
            model: "test/whisper".to_owned(),
            max_seconds: 120,
            language: String::new(),
            zero_data_retention: true,
        });
        config.validate().expect("valid configuration");
        let blobs = config.blobs();
        let mut files = FileConfig::default(&blobs);
        files.extractor_path = Some(real_extractor_path());
        files.character_limit = EXTRACTION_LIMIT;
        let tick = Arc::clone(&clock);
        let store = Arc::new(
            Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
                .expect("opens the store")
                .with_clock(Arc::new(move || tick.load(Ordering::SeqCst))),
        );
        let org = store
            .orgs()
            .create(NewOrg {
                name: format!("Org {label}"),
                slug: format!("org-{label}-{}-{n}", std::process::id()),
                config_json: "{}".to_owned(),
            })
            .expect("creates the org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: format!("Agent {label}"),
                    slug: format!("agent-{label}-{n}"),
                    model: "fake-model".to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
            .id;
        store
            .instructions()
            .save(
                org,
                agent,
                0,
                "{}",
                "# Agent\n\nYou are the attendant.",
                true,
            )
            .expect("writes the instructions");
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
                    integration_id: None,
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(format!("peer-main-{}", AgentId::generate())),
                    target_department: None,
                },
            )
            .expect("creates the conversation")
            .id;
        Self {
            folder,
            blobs,
            store,
            org,
            agent,
            integration,
            conversation,
            clock,
            config,
            files,
            fake,
            server_task,
        }
    }

    fn advance(&self, ms: i64) {
        self.clock.fetch_add(ms, Ordering::SeqCst);
    }

    fn reopen_store(&self) -> Arc<Store> {
        let tick = Arc::clone(&self.clock);
        Arc::new(
            Store::open_at(&self.folder.join("harness.db"), &self.folder.join("rag.db"))
                .expect("reopens the store")
                .with_clock(Arc::new(move || tick.load(Ordering::SeqCst))),
        )
    }

    fn state(&self, transcription: bool, flow: Option<Flow>) -> ServerState {
        let store = Arc::clone(&self.store);
        self.state_with_store(store, transcription, flow)
    }

    fn state_with_store(
        &self,
        store: Arc<Store>,
        transcription: bool,
        flow: Option<Flow>,
    ) -> ServerState {
        let mut config = self.config.clone();
        if !transcription {
            config.transcription = None;
        }
        let mut state = ServerState::new(store, config)
            .expect("server state")
            .with_files(self.files.clone());
        if transcription && let Some(section) = self.config.transcription.as_ref() {
            let client = TranscriptionClient::from_config(
                section,
                Secret::new("test-transcription-key".to_owned()),
            )
            .expect("transcription client");
            state = state.with_transcription_client(Some(Arc::new(client)));
        }
        if let Some(flow) = flow {
            state = state
                .with_turn(flow, Duration::from_millis(50))
                .with_inbound_quiet(Duration::ZERO);
        }
        state
    }

    fn conversation_in(&self, channel: &str, integration: Option<IntegrationId>) -> ConversationId {
        let peer = format!("peer-{}", poph_types::ConversationId::generate());
        self.store
            .conversations()
            .create(
                self.org,
                NewConversation {
                    agent_id: self.agent,
                    integration_id: integration,
                    channel: channel.to_owned(),
                    external_peer: Some(peer),
                    target_department: None,
                },
            )
            .expect("creates the conversation")
            .id
    }

    fn ready_message(&self, request: ReadyRequest<'_>) -> (MessageId, AttachmentId) {
        let message = self
            .store
            .messages()
            .write_with_attachments(
                self.org,
                NewMessage {
                    conversation_id: request.conversation,
                    direction: Direction::Inbound,
                    role: Role::User,
                    origin: request.origin,
                    author_name: None,
                    text: String::new(),
                    attachments_json: "[]".to_owned(),
                    external_id: Some(format!("MSG-{}", request.label)),
                    turn_id: None,
                },
                &[NewChannelAttachment {
                    name: request.name.to_owned(),
                    mime: request.mime.to_owned(),
                    size_bytes: 0,
                    sha256: String::new(),
                    blob_path: String::new(),
                    extracted_text: None,
                    extraction_status: "pending",
                    stored_at: None,
                }],
            )
            .expect("writes the message with a pending attachment");
        let attachment_id = self
            .store
            .messages()
            .attachments(self.org, message.id)
            .expect("lists attachments")[0]
            .id;
        let written =
            poph_files::blob::write(&self.blobs, self.org, request.bytes).expect("writes the blob");
        let blob_path = written
            .path
            .strip_prefix(&self.blobs)
            .expect("blob path inside the blob folder")
            .to_string_lossy()
            .replace('\\', "/");
        let now = self.store.now();
        let lease = self
            .store
            .media()
            .reserve(
                self.org,
                attachment_id,
                MediaWorkKind::Download,
                "test-downloader",
                now + 60_000,
            )
            .expect("reserves the download")
            .expect("download reserved");
        self.store
            .media()
            .complete_download(
                &lease,
                DownloadedMedia {
                    name: Some(request.name.to_owned()),
                    mime: request.mime.to_owned(),
                    size_bytes: request.bytes.len() as u64,
                    sha256: written.sha256,
                    blob_path,
                    kind: request.kind.to_owned(),
                    voice: false,
                    forwarded: false,
                    dangerous: request.dangerous,
                    duration_ms: request.declared_duration_ms,
                    stored_at: Some(now),
                },
            )
            .expect("completes the download");
        (message.id, attachment_id)
    }

    fn enqueue_inbox(&self, conversation: ConversationId, message: MessageId, label: &str) {
        let event = InputEvent {
            conversation,
            message,
        }
        .for_json()
        .expect("encodes the input event");
        self.store
            .inbox()
            .receive(
                self.org,
                NewInboxItem {
                    integration_id: self.integration,
                    external_id: format!("EXT-{label}"),
                    event_json: event,
                },
            )
            .expect("records the inbox entry");
    }

    fn attachment(&self, id: AttachmentId) -> poph_store::AttachmentRecord {
        self.store
            .media()
            .attachment(self.org, id)
            .expect("reads the attachment")
            .expect("attachment exists")
    }

    async fn wait_attachment(
        &self,
        id: AttachmentId,
        what: &str,
        condition: impl Fn(&poph_store::AttachmentRecord) -> bool,
    ) -> poph_store::AttachmentRecord {
        for _ in 0..1000 {
            if let Ok(Some(record)) = self.store.media().attachment(self.org, id)
                && condition(&record)
            {
                return record;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("attachment did not reach {what}: {:?}", self.attachment(id));
    }

    fn engine(&self, scripts: Vec<Script>) -> (TurnEngine, Arc<FakeProvider>) {
        let fake = Arc::new(FakeProvider::with_scripts(scripts));
        let provider: Arc<dyn LlmProvider> = fake.clone();
        let config = ConfigHot::new(
            Arc::clone(&self.store),
            HotConfigOptions::default(),
            MetricsMemory::own(),
        );
        let limiter = Arc::new(Limiter::new(LimitOptions::default(), MetricsMemory::own()));
        let engine = TurnEngine::new(
            Arc::clone(&self.store),
            config,
            limiter,
            provider,
            TurnOptions::default(),
            MetricsTurn::own(),
        );
        (engine, fake)
    }

    fn flow(&self, engine: Arc<TurnEngine>) -> Flow {
        let processor = Arc::new(TurnProcessor::new(engine));
        let actors = Actors::new(
            processor.clone(),
            ActorOptions::default(),
            MetricsMemory::own(),
        );
        let flow = Flow::with_metrics(
            Arc::clone(&self.store),
            actors,
            FlowOptions::default(),
            MetricsFlow::own(),
        );
        processor.attach_io(flow.clone());
        flow
    }

    fn turns(&self) -> Vec<poph_store::Turn> {
        self.store
            .turns()
            .list(self.org, self.conversation, Page::with_limit(200))
            .expect("lists the turns")
    }

    fn outbox(&self) -> Vec<poph_store::OutboxItem> {
        self.store
            .outbox()
            .list_pending(self.org, 100)
            .expect("lists the output queue")
    }

    fn pending_inbox(&self) -> u64 {
        self.store
            .inbox()
            .count_pending(self.org)
            .expect("counts pending inbox entries")
    }

    fn due_inbox(&self) -> usize {
        self.store
            .inbox()
            .list_pending(self.org, 100)
            .expect("lists due inbox entries")
            .len()
    }

    fn updated_events(&self, message: MessageId) -> usize {
        self.store
            .org_events()
            .list_since(self.org, None, 1000)
            .expect("lists org events")
            .into_iter()
            .filter(|event| {
                event.kind == EVENT_MESSAGE_UPDATED
                    && event.conversation_id == Some(self.conversation)
                    && serde_json::from_str::<Value>(&event.payload).ok()
                        == Some(json!({"message_id": message.to_string()}))
            })
            .count()
    }
}

struct ReadyRequest<'a> {
    conversation: ConversationId,
    label: &'a str,
    name: &'a str,
    mime: &'a str,
    bytes: &'a [u8],
    kind: &'a str,
    declared_duration_ms: Option<i64>,
    origin: Origin,
    dangerous: bool,
}

impl Drop for Scenario {
    fn drop(&mut self) {
        self.server_task.abort();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../poph-files/tests/fixtures")
        .join(name);
    fs::read(&path).unwrap_or_else(|error| panic!("fixture {name}: {error}"))
}

fn ogg_bytes() -> Vec<u8> {
    fixture("teste-AB-voz.ogg")
}

fn wav_bytes(seconds: u32) -> Vec<u8> {
    let sample_rate = 8_000u32;
    let channels = 1u16;
    let bits = 16u16;
    let block_align = channels * (bits / 8);
    let byte_rate = sample_rate * u32::from(block_align);
    let data_len = byte_rate * seconds;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.resize(44 + data_len as usize, 0);
    out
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
            panic!("poph-extractor binary not found; build the poph-files crate before running this test")
        })
}

fn reply(text: &str) -> Script {
    Script::Events(vec![
        LlmEvent::Text(text.to_owned()),
        LlmEvent::Usage(Usage {
            input: 120,
            output: 30,
        }),
        LlmEvent::End(FinishReason::Completed),
    ])
}

fn request_text(request: &Request) -> String {
    let mut text = String::new();
    for message in &request.messages {
        match message {
            LlmMessage::System(content) => {
                text.push_str(content);
                text.push('\n');
            }
            LlmMessage::User(parts) => {
                for part in parts {
                    if let Part::Text(content) = part {
                        text.push_str(content);
                        text.push('\n');
                    }
                }
            }
            LlmMessage::Assistant { text: content, .. } => {
                text.push_str(content);
                text.push('\n');
            }
            LlmMessage::TransitionOutcome { content, .. } => {
                text.push_str(content);
                text.push('\n');
            }
        }
    }
    text
}

async fn wait_until(what: &str, condition: impl Fn() -> bool) {
    for _ in 0..1000 {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{what} did not happen in time");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn audio_rounds_duration_to_the_second_and_respects_the_limit() {
    let scenario = Scenario::new("duration").await;
    scenario.fake.respond(
        200,
        json!({"text":"two minutes ok","language":"pt","cost_micros":9}),
    );
    let conversation = scenario.conversation;
    let at_limit = wav_bytes(120);
    let (first_message, first_id) = scenario.ready_message(ReadyRequest {
        conversation,
        label: "at-limit",
        name: "at-limit.wav",
        mime: "audio/wav",
        bytes: &at_limit,
        kind: "audio",
        declared_duration_ms: Some(999_000),
        origin: Origin::Agent,
        dangerous: false,
    });
    let state = scenario.state(true, None);
    let report = media_process::run_pass(&state).await;
    assert!(report.transcriptions >= 1, "{report:?}");
    let first = scenario.attachment(first_id);
    assert_eq!(first.transcription_status, "ok");
    assert_eq!(first.transcription_text.as_deref(), Some("two minutes ok"));
    assert_eq!(first.transcription_model.as_deref(), Some("test/whisper"));
    assert_eq!(first.transcription_language.as_deref(), Some("pt"));
    assert_eq!(first.transcription_cost_micros, Some(9));
    assert_eq!(first.transcription_status, "ok");
    assert_eq!(first.duration_ms, Some(120_000));
    assert_eq!(first.extraction_status, "skipped");
    assert_eq!(scenario.fake.calls(), 1);
    assert_eq!(scenario.updated_events(first_message), 2);

    let over_limit = wav_bytes(121);
    let (_, over_id) = scenario.ready_message(ReadyRequest {
        conversation,
        label: "over-limit",
        name: "over-limit.wav",
        mime: "audio/wav",
        bytes: &over_limit,
        kind: "audio",
        declared_duration_ms: Some(5_000),
        origin: Origin::Agent,
        dangerous: false,
    });
    media_process::run_pass(&state).await;
    let over = scenario.attachment(over_id);
    assert_eq!(over.transcription_status, "too_long");
    assert_eq!(over.duration_ms, Some(121_000));
    assert_eq!(over.transcription_text, None);
    assert_eq!(
        scenario.fake.calls(),
        1,
        "audio above the limit makes no transcription call"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn measured_duration_wins_over_declared_and_missing_duration_does_not_transcribe() {
    let scenario = Scenario::new("measured").await;
    scenario.fake.respond(
        200,
        json!({"text":"short audio","language":"pt","seconds":4.0,"cost_micros":5}),
    );
    let conversation = scenario.conversation;
    let ogg = ogg_bytes();
    let (_, declared_id) = scenario.ready_message(ReadyRequest {
        conversation,
        label: "declared-false",
        name: "voice-declared.ogg",
        mime: "audio/ogg",
        bytes: &ogg,
        kind: "audio",
        declared_duration_ms: Some(300_000),
        origin: Origin::Agent,
        dangerous: false,
    });
    let (_, undeclared_id) = scenario.ready_message(ReadyRequest {
        conversation,
        label: "declared-absent",
        name: "voice-absent.ogg",
        mime: "audio/ogg",
        bytes: &ogg,
        kind: "audio",
        declared_duration_ms: None,
        origin: Origin::Agent,
        dangerous: false,
    });
    let (_, unreadable_id) = scenario.ready_message(ReadyRequest {
        conversation,
        label: "no-duration",
        name: "unreadable.ogg",
        mime: "audio/ogg",
        bytes: b"not an audio file",
        kind: "audio",
        declared_duration_ms: None,
        origin: Origin::Agent,
        dangerous: false,
    });
    let state = scenario.state(true, None);
    media_process::run_pass(&state).await;
    let declared = scenario.attachment(declared_id);
    assert_eq!(declared.transcription_status, "ok");
    let measured = declared.duration_ms.expect("measured duration");
    assert!(
        (measured - 4_006).abs() <= 500,
        "measured duration must replace the declared one: {measured}"
    );
    let undeclared = scenario.attachment(undeclared_id);
    assert_eq!(undeclared.transcription_status, "ok");
    assert!(undeclared.duration_ms.is_some());
    let unreadable = scenario.attachment(unreadable_id);
    assert_eq!(unreadable.transcription_status, "none");
    assert_eq!(unreadable.duration_ms, None);
    assert_eq!(scenario.fake.calls(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disabled_unsupported_empty_and_retry_policies() {
    let scenario = Scenario::new("policies").await;
    let conversation = scenario.conversation;
    let ogg = ogg_bytes();
    let (_, disabled_id) = scenario.ready_message(ReadyRequest {
        conversation,
        label: "disabled",
        name: "voice-disabled.ogg",
        mime: "audio/ogg",
        bytes: &ogg,
        kind: "audio",
        declared_duration_ms: None,
        origin: Origin::Agent,
        dangerous: false,
    });
    let disabled_state = scenario.state(false, None);
    media_process::run_pass(&disabled_state).await;
    let disabled = scenario.attachment(disabled_id);
    assert_eq!(disabled.transcription_status, "disabled");
    assert_eq!(disabled.transcription_text, None);
    assert!(disabled.duration_ms.is_some());
    assert_eq!(scenario.fake.calls(), 0);

    let state = scenario.state(true, None);
    let (_, amr_id) = scenario.ready_message(ReadyRequest {
        conversation,
        label: "amr",
        name: "voice.amr",
        mime: "audio/amr",
        bytes: b"#!AMR\n\x00\x00\x00",
        kind: "audio",
        declared_duration_ms: Some(5_000),
        origin: Origin::Agent,
        dangerous: false,
    });
    media_process::run_pass(&state).await;
    let amr = scenario.attachment(amr_id);
    assert_eq!(amr.transcription_status, "unsupported");
    assert_eq!(amr.transcription_text, None);
    assert_eq!(scenario.fake.calls(), 0);

    scenario
        .fake
        .respond(200, json!({"text":"   ","language":"pt","cost_micros":11}));
    let (_, empty_id) = scenario.ready_message(ReadyRequest {
        conversation,
        label: "empty",
        name: "voice-empty.ogg",
        mime: "audio/ogg",
        bytes: &ogg,
        kind: "audio",
        declared_duration_ms: None,
        origin: Origin::Agent,
        dangerous: false,
    });
    media_process::run_pass(&state).await;
    let empty = scenario.attachment(empty_id);
    assert_eq!(empty.transcription_status, "empty");
    assert_eq!(empty.transcription_text, None);
    assert_eq!(empty.transcription_model.as_deref(), Some("test/whisper"));
    assert_eq!(empty.transcription_language.as_deref(), Some("pt"));
    assert_eq!(empty.transcription_cost_micros, Some(11));
    assert_eq!(scenario.fake.calls(), 1);

    scenario.fake.respond_sequence(vec![
        (500, json!({"error":{"message":"busy"}})),
        (429, json!({"error":{"message":"slow"}})),
        (
            200,
            json!({"text":"after retry","language":"pt","cost_micros":21}),
        ),
    ]);
    let (_, retried_id) = scenario.ready_message(ReadyRequest {
        conversation,
        label: "retried",
        name: "voice-retried.ogg",
        mime: "audio/ogg",
        bytes: &ogg,
        kind: "audio",
        declared_duration_ms: None,
        origin: Origin::Agent,
        dangerous: false,
    });
    media_process::run_pass(&state).await;
    let retried = scenario.attachment(retried_id);
    assert_eq!(retried.transcription_status, "ok");
    assert_eq!(retried.transcription_text.as_deref(), Some("after retry"));
    assert_eq!(retried.transcription_cost_micros, Some(21));
    assert_eq!(scenario.fake.calls(), 4);

    scenario.fake.respond_sequence(vec![
        (500, json!({"error":{"message":"busy"}})),
        (500, json!({"error":{"message":"busy"}})),
        (500, json!({"error":{"message":"busy"}})),
    ]);
    let (_, exhausted_id) = scenario.ready_message(ReadyRequest {
        conversation,
        label: "exhausted",
        name: "voice-exhausted.ogg",
        mime: "audio/ogg",
        bytes: &ogg,
        kind: "audio",
        declared_duration_ms: None,
        origin: Origin::Agent,
        dangerous: false,
    });
    media_process::run_pass(&state).await;
    let exhausted = scenario.attachment(exhausted_id);
    assert_eq!(exhausted.transcription_status, "failed");
    assert_eq!(exhausted.transcription_text, None);
    assert_eq!(scenario.fake.calls(), 7);

    scenario
        .fake
        .respond(401, json!({"error":{"message":"invalid provider key"}}));
    let (_, rejected_id) = scenario.ready_message(ReadyRequest {
        conversation,
        label: "rejected",
        name: "voice-rejected.ogg",
        mime: "audio/ogg",
        bytes: &ogg,
        kind: "audio",
        declared_duration_ms: None,
        origin: Origin::Agent,
        dangerous: false,
    });
    media_process::run_pass(&state).await;
    let rejected = scenario.attachment(rejected_id);
    assert_eq!(rejected.transcription_status, "failed");
    assert_eq!(
        scenario.fake.calls(),
        8,
        "a refused request does not try again"
    );
    media_process::run_pass(&state).await;
    assert_eq!(
        scenario.fake.calls(),
        8,
        "terminal transcription states are never repeated"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_workers_and_restart_make_one_call_and_four_run_together() {
    let scenario = Scenario::new("once").await;
    scenario.fake.respond(
        200,
        json!({"text":"once only","language":"pt","cost_micros":7}),
    );
    scenario.fake.set_delay(Duration::from_millis(80));
    let (_, id) = scenario.ready_message(ReadyRequest {
        conversation: scenario.conversation,
        label: "once",
        name: "voice-once.ogg",
        mime: "audio/ogg",
        bytes: &ogg_bytes(),
        kind: "audio",
        declared_duration_ms: None,
        origin: Origin::Agent,
        dangerous: false,
    });
    let state = scenario.state(true, None);
    let (first, second) = tokio::join!(
        media_process::run_pass(&state),
        media_process::run_pass(&state)
    );
    assert!(first.reserved + second.reserved >= 1);
    let record = scenario.attachment(id);
    assert_eq!(record.transcription_status, "ok");
    assert_eq!(record.transcription_text.as_deref(), Some("once only"));
    assert_eq!(scenario.fake.calls(), 1);

    let reopened = scenario.reopen_store();
    let restarted = scenario.state_with_store(reopened, true, None);
    media_process::run_pass(&restarted).await;
    assert_eq!(
        scenario.fake.calls(),
        1,
        "a restart does not transcribe a ready audio again"
    );

    let parallel = Scenario::new("parallel").await;
    parallel
        .fake
        .respond(200, json!({"text":"parallel","cost_micros":1}));
    parallel.fake.set_delay(Duration::from_millis(80));
    let ogg = ogg_bytes();
    let mut ids = Vec::new();
    for index in 0..5 {
        let label = format!("parallel-{index}");
        let name = format!("voice-{index}.ogg");
        let (_, id) = parallel.ready_message(ReadyRequest {
            conversation: parallel.conversation,
            label: &label,
            name: &name,
            mime: "audio/ogg",
            bytes: &ogg,
            kind: "audio",
            declared_duration_ms: None,
            origin: Origin::Agent,
            dangerous: false,
        });
        ids.push(id);
    }
    let parallel_state = parallel.state(true, None);
    media_process::run_pass(&parallel_state).await;
    for id in ids {
        assert_eq!(parallel.attachment(id).transcription_status, "ok");
    }
    assert_eq!(parallel.fake.calls(), 5);
    let peak = parallel.fake.max_active.load(Ordering::SeqCst);
    assert!(peak >= 2, "transcriptions run concurrently: {peak}");
    assert!(
        peak <= 4,
        "at most four transcriptions run together: {peak}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn document_reasons_truncation_and_no_transcriber_calls() {
    let scenario = Scenario::new("documents").await;
    let conversation = scenario.conversation;
    let pdf = fixture("teste-AB-restrito.pdf");
    let (readable_message, readable_id) = ready_document(
        &scenario,
        conversation,
        "readable",
        "contract.pdf",
        "application/pdf",
        &pdf,
        false,
    );
    let password = fixture("teste-AB-comsenha.pdf");
    let (_, password_id) = ready_document(
        &scenario,
        conversation,
        "password",
        "secret.pdf",
        "application/pdf",
        &password,
        false,
    );
    let damaged = fixture("broken.pdf");
    let (_, damaged_id) = ready_document(
        &scenario,
        conversation,
        "damaged",
        "broken.pdf",
        "application/pdf",
        &damaged,
        false,
    );
    let scanned = fixture("scan.pdf");
    let (_, scanned_id) = ready_document(
        &scenario,
        conversation,
        "scanned",
        "scan.pdf",
        "application/pdf",
        &scanned,
        false,
    );
    let (_, dangerous_id) = ready_document(
        &scenario,
        conversation,
        "dangerous",
        "tool.exe",
        "application/octet-stream",
        b"secret-document-body-xyz",
        true,
    );
    let (_, legacy_id) = ready_document(
        &scenario,
        conversation,
        "legacy",
        "old.doc",
        "application/msword",
        b"legacy document",
        false,
    );
    let large_text = "a".repeat(70_000);
    let (_, truncated_id) = ready_document(
        &scenario,
        conversation,
        "truncated",
        "large.txt",
        "text/plain",
        large_text.as_bytes(),
        false,
    );
    let state = scenario.state(true, None);
    let report = media_process::run_pass(&state).await;
    assert!(report.readings >= 7, "{report:?}");
    let readable = scenario.attachment(readable_id);
    assert_eq!(readable.extraction_status, "ok");
    assert_eq!(readable.extraction_reason, None);
    assert!(!readable.extraction_truncated);
    let text = readable.extracted_text.expect("extracted text");
    assert!(text.contains("ZEBRA-4821"), "{text}");
    assert!(text.lines().count() >= 4, "{text}");
    assert_eq!(readable.transcription_status, "none");
    assert!(scenario.updated_events(readable_message) >= 2);
    assert_eq!(scenario.attachment(password_id).extraction_status, "failed");
    assert_eq!(
        scenario
            .attachment(password_id)
            .extraction_reason
            .as_deref(),
        Some("password")
    );
    assert_eq!(scenario.attachment(damaged_id).extraction_status, "failed");
    assert_eq!(
        scenario.attachment(damaged_id).extraction_reason.as_deref(),
        Some("damaged")
    );
    assert_eq!(scenario.attachment(scanned_id).extraction_status, "failed");
    assert_eq!(
        scenario.attachment(scanned_id).extraction_reason.as_deref(),
        Some("no_text")
    );
    let dangerous = scenario.attachment(dangerous_id);
    assert_eq!(dangerous.extraction_status, "failed");
    assert_eq!(dangerous.extraction_reason.as_deref(), Some("dangerous"));
    assert_eq!(dangerous.extracted_text, None);
    assert_eq!(scenario.attachment(legacy_id).extraction_status, "failed");
    assert_eq!(
        scenario.attachment(legacy_id).extraction_reason.as_deref(),
        Some("unsupported")
    );
    let truncated = scenario.attachment(truncated_id);
    assert_eq!(truncated.extraction_status, "ok");
    assert!(truncated.extraction_truncated);
    let stored = truncated.extracted_text.expect("stored text");
    assert_eq!(stored.chars().count(), EXTRACTION_LIMIT);
    assert_eq!(scenario.fake.calls(), 0);

    let metrics = state.registry.render();
    assert!(
        metrics.contains("poph_media_reading_total{outcome=\"ok\"} 2\n"),
        "{metrics}"
    );
    assert!(
        metrics.contains("poph_media_reading_total{outcome=\"failed\"} 5\n"),
        "{metrics}"
    );
    assert!(
        metrics.contains("poph_media_reading_failures_total{reason=\"password\"} 1\n"),
        "{metrics}"
    );
    assert!(
        metrics.contains("poph_media_reading_duration_seconds_count 7\n"),
        "{metrics}"
    );
    assert!(!metrics.contains("secret-document-body-xyz"));
    assert!(!metrics.contains("contract.pdf"));
    assert!(!metrics.contains("ZEBRA-4821"));
}

fn ready_document(
    scenario: &Scenario,
    conversation: ConversationId,
    label: &str,
    name: &str,
    mime: &str,
    bytes: &[u8],
    dangerous: bool,
) -> (MessageId, AttachmentId) {
    scenario.ready_message(ReadyRequest {
        conversation,
        label,
        name,
        mime,
        bytes,
        kind: "document",
        declared_duration_ms: None,
        origin: Origin::Agent,
        dangerous,
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn assistant_waits_for_the_transcription_then_answers_once() {
    let scenario = Scenario::new("wait-finish").await;
    scenario
        .fake
        .respond(200, json!({"text":"hello transcript secret-word-xyz","language":"pt","seconds":4.0,"cost_micros":42}));
    let (engine, fake) = scenario.engine(vec![reply("answered after transcript")]);
    let flow = scenario.flow(Arc::new(engine));
    let ogg = ogg_bytes();
    let (message, attachment_id) = scenario.ready_message(ReadyRequest {
        conversation: scenario.conversation,
        label: "wait-audio",
        name: "secret-audio-name.ogg",
        mime: "audio/ogg",
        bytes: &ogg,
        kind: "audio",
        declared_duration_ms: Some(300_000),
        origin: Origin::Agent,
        dangerous: false,
    });
    scenario.enqueue_inbox(scenario.conversation, message, "wait-audio");
    let state = scenario.state(true, Some(flow));
    dispatch_once(&state);
    assert_eq!(scenario.pending_inbox(), 1);
    assert_eq!(scenario.due_inbox(), 0, "the assistant waits for the audio");
    assert!(scenario.turns().is_empty());

    media_process::run_pass(&state).await;
    let record = scenario.attachment(attachment_id);
    assert_eq!(record.transcription_status, "ok");
    dispatch_once(&state);
    wait_until("the assistant turn to complete", || {
        scenario
            .turns()
            .iter()
            .filter(|turn| turn.state == TurnState::Completed)
            .count()
            == 1
    })
    .await;
    let received = fake.received();
    assert_eq!(received.len(), 1, "one model call");
    let prompt = request_text(&received[0]);
    assert!(
        prompt.contains("hello transcript secret-word-xyz"),
        "{prompt}"
    );
    assert!(prompt.contains("0:04"), "{prompt}");
    assert_eq!(scenario.outbox().len(), 1);
    assert_eq!(scenario.updated_events(message), 2);

    media_process::run_pass(&state).await;
    dispatch_once(&state);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(scenario.outbox().len(), 1, "no second reply");
    assert_eq!(fake.received().len(), 1, "no second model call");

    let metrics = state.registry.render();
    assert!(
        metrics.contains("poph_media_transcription_total{outcome=\"ok\"} 1\n"),
        "{metrics}"
    );
    assert!(
        metrics.contains("poph_media_transcription_cost_micros_total 42\n"),
        "{metrics}"
    );
    assert!(
        metrics.contains("poph_media_transcription_audio_seconds_total 4\n"),
        "{metrics}"
    );
    assert!(!metrics.contains("hello transcript secret-word-xyz"));
    assert!(!metrics.contains("secret-audio-name.ogg"));
    assert!(!metrics.contains("secret-word-xyz"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn assistant_answers_at_ninety_seconds_without_content_and_not_again_later() {
    let scenario = Scenario::new("wait-deadline").await;
    scenario.fake.respond(
        200,
        json!({"text":"late transcript secret-late-xyz","language":"pt","cost_micros":13}),
    );
    let hold = scenario.fake.hold_next();
    let (engine, fake) = scenario.engine(vec![reply("answered without the transcript")]);
    let flow = scenario.flow(Arc::new(engine));
    let ogg = ogg_bytes();
    let (message, attachment_id) = scenario.ready_message(ReadyRequest {
        conversation: scenario.conversation,
        label: "deadline-audio",
        name: "late.ogg",
        mime: "audio/ogg",
        bytes: &ogg,
        kind: "audio",
        declared_duration_ms: None,
        origin: Origin::Agent,
        dangerous: false,
    });
    scenario.enqueue_inbox(scenario.conversation, message, "deadline-audio");
    let state = scenario.state(true, Some(flow));
    let worker = media_process::start(&state);
    hold.entered.notified().await;
    dispatch_once(&state);
    assert_eq!(scenario.due_inbox(), 0, "the assistant waits for the audio");
    scenario.advance(MEDIA_WAIT_MS - 1);
    dispatch_once(&state);
    assert!(scenario.turns().is_empty(), "still inside the deadline");
    scenario.advance(1);
    dispatch_once(&state);
    wait_until("the assistant turn to complete", || {
        scenario
            .turns()
            .iter()
            .filter(|turn| turn.state == TurnState::Completed)
            .count()
            == 1
    })
    .await;
    let received = fake.received();
    assert_eq!(received.len(), 1);
    let prompt = request_text(&received[0]);
    assert!(
        !prompt.contains("late transcript secret-late-xyz"),
        "{prompt}"
    );
    assert_eq!(scenario.outbox().len(), 1);
    hold.release.notify_one();
    let record = scenario
        .wait_attachment(attachment_id, "transcribed", |record| {
            record.transcription_status == "ok"
        })
        .await;
    assert_eq!(
        record.transcription_text.as_deref(),
        Some("late transcript secret-late-xyz")
    );
    dispatch_once(&state);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        scenario.outbox().len(),
        1,
        "no second reply after the content arrives"
    );
    assert_eq!(fake.received().len(), 1, "no second model call");
    assert_eq!(
        scenario
            .turns()
            .iter()
            .filter(|turn| turn.state == TurnState::Completed)
            .count(),
        1
    );
    worker.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn assistant_waits_for_document_reading() {
    let scenario = Scenario::new("wait-document").await;
    let (engine, fake) = scenario.engine(vec![reply("read the document")]);
    let flow = scenario.flow(Arc::new(engine));
    let bytes = b"secret-document-text-xyz";
    let (message, attachment_id) = ready_document(
        &scenario,
        scenario.conversation,
        "wait-document",
        "secret-document-name.txt",
        "text/plain",
        bytes,
        false,
    );
    scenario.enqueue_inbox(scenario.conversation, message, "wait-document");
    let state = scenario.state(true, Some(flow));
    dispatch_once(&state);
    assert_eq!(
        scenario.due_inbox(),
        0,
        "the assistant waits for the document"
    );
    media_process::run_pass(&state).await;
    assert_eq!(scenario.attachment(attachment_id).extraction_status, "ok");
    dispatch_once(&state);
    wait_until("the assistant turn to complete", || {
        scenario
            .turns()
            .iter()
            .filter(|turn| turn.state == TurnState::Completed)
            .count()
            == 1
    })
    .await;
    let received = fake.received();
    assert_eq!(received.len(), 1);
    assert!(
        request_text(&received[0]).contains("secret-document-text-xyz"),
        "the assistant reads the extracted document text"
    );
    assert_eq!(scenario.fake.calls(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn personal_no_assistant_and_device_audio_transcribe_without_the_assistant() {
    let scenario = Scenario::new("independent").await;
    scenario.fake.respond(
        200,
        json!({"text":"independent audio","language":"pt","cost_micros":3}),
    );
    let (engine, fake_provider) = scenario.engine(Vec::new());
    let flow = scenario.flow(Arc::new(engine));
    let personal = scenario.conversation_in("whatsapp", None);
    let no_assistant_integration: IntegrationId = scenario
        .store
        .create_org_integration(
            scenario.org,
            IntegrationOwner::None,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({}),
            None,
        )
        .expect("creates a no-assistant integration")
        .id
        .parse()
        .expect("integration id");
    let no_assistant = scenario.conversation_in("whatsapp", Some(no_assistant_integration));
    let device_conversation = scenario.conversation_in("whatsapp", None);
    let ogg = ogg_bytes();
    let (personal_message, personal_attachment) = scenario.ready_message(ReadyRequest {
        conversation: personal,
        label: "personal",
        name: "personal.ogg",
        mime: "audio/ogg",
        bytes: &ogg,
        kind: "audio",
        declared_duration_ms: None,
        origin: Origin::Agent,
        dangerous: false,
    });
    let (_, no_assistant_attachment) = scenario.ready_message(ReadyRequest {
        conversation: no_assistant,
        label: "no-assistant",
        name: "no-assistant.ogg",
        mime: "audio/ogg",
        bytes: &ogg,
        kind: "audio",
        declared_duration_ms: None,
        origin: Origin::Agent,
        dangerous: false,
    });
    let (device_message, device_attachment) = scenario.ready_message(ReadyRequest {
        conversation: device_conversation,
        label: "device-audio",
        name: "device.ogg",
        mime: "audio/ogg",
        bytes: &ogg,
        kind: "audio",
        declared_duration_ms: None,
        origin: Origin::Device,
        dangerous: false,
    });
    assert_ne!(personal_message, device_message);
    let state = scenario.state(true, Some(flow));
    media_process::run_pass(&state).await;
    for id in [
        personal_attachment,
        no_assistant_attachment,
        device_attachment,
    ] {
        let record = scenario.attachment(id);
        assert_eq!(record.transcription_status, "ok");
        assert_eq!(
            record.transcription_text.as_deref(),
            Some("independent audio")
        );
    }
    assert_eq!(scenario.fake.calls(), 3);
    assert!(fake_provider.received().is_empty());
    assert!(
        scenario
            .store
            .turns()
            .list(scenario.org, personal, Page::with_limit(10))
            .expect("lists personal turns")
            .is_empty()
    );
    assert!(scenario.outbox().is_empty());
}
