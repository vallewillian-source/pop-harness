use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use base64::Engine as _;
use poph_agent::Backoff;
use poph_evolution::{ATTACHMENT_CAP, ConfigEvolution, EvolutionClient};
use poph_files::FileConfig;
use poph_flows::ProducedEffect;
use poph_flows::ir::{DocumentFieldValue, Effect};
use poph_server::document_delivery::NO_FILE_CHANNEL_REASON;
use poph_server::document_text::format_yes_no;
use poph_server::evolution::EvolutionChannel;
use poph_server::flow_effects::{FlowEffectOptions, FlowEffects, effect_of_transition};
use poph_server::flow_metrics::FlowMetrics;
use poph_server::whatsapp_output::{WhatsAppOutput, WhatsAppOutputOptions};
use poph_store::{
    ConversationStatus, ExecutionStart, ExecutionState, FlowEffect, NewAgent, NewConversation,
    NewFlowRevisionDocument, NewLibraryFile, NewOrg, Page, Store, StoredExecution,
    TransitionEffect, TurnState,
};
use poph_types::{
    AgentId, ClosedBy, ConversationId, EffectState, EventActor, ExecutionId, ExecutionStatus,
    FileId, FlowId, HarnessConfig, IntegrationId, OrgId, PromptLocale, RecordEventKind, RecordId,
    Registry as MetricsRegistry, RevisionId, Secret,
};
use serde_json::{Value, json};

const PHONE: &str = "5521999990001";
const KEY: &str = "chave-evo-doc13-teste";
const COMPONENT: &str = "send_proposal";
const DOCUMENT_NAME: &str = "proposta.pdf";

fn fixture(relative: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../poph-files/tests/fixtures")
        .join(relative);
    fs::read(&path).unwrap_or_else(|error| panic!("fixture {relative}: {error}"))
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

fn captured_logs() -> Arc<Mutex<Vec<u8>>> {
    crate::common::logs::captured_debug()
}

#[derive(Clone, Debug)]
struct Record {
    route: String,
    body: Value,
}

#[derive(Clone)]
struct FakeEvolution {
    records: Arc<Mutex<Vec<Record>>>,
}

async fn receive_evolution(
    State(evo): State<FakeEvolution>,
    AxumPath((route, _instance)): AxumPath<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> (StatusCode, Json<Value>) {
    let parsed = crate::common::evolution_multipart::evolution_body(&headers, &body);
    let mut records = evo.records.lock().unwrap();
    records.push(Record {
        route,
        body: parsed,
    });
    (
        StatusCode::OK,
        Json(json!({"key": {"id": format!("MSG-DOC-{}", records.len())}})),
    )
}

async fn start_fake_evolution() -> (String, FakeEvolution, tokio::task::JoinHandle<()>) {
    let fake = FakeEvolution {
        records: Arc::new(Mutex::new(Vec::new())),
    };
    let router = Router::new()
        .route("/message/{route}/{instance}", post(receive_evolution))
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port of the fake Evolution");
    let address = listener
        .local_addr()
        .expect("address of the fake Evolution");
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{address}"), fake, task)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Surface {
    WhatsApp,
    Test,
    Adapter,
    Console,
}

struct Scenario {
    store: Arc<Store>,
    clock: Arc<AtomicI64>,
    org: OrgId,
    agent: AgentId,
    conversation: ConversationId,
    case: RecordId,
    flow: FlowId,
    revision: RevisionId,
    file_id: FileId,
    blobs: PathBuf,
    dir: PathBuf,
    channels: Vec<EvolutionChannel>,
    evo: FakeEvolution,
    evo_task: tokio::task::JoinHandle<()>,
    metrics: Arc<FlowMetrics>,
}

impl Scenario {
    async fn fresh(label: &str, surface: Surface, language: Option<&str>, fields: Value) -> Self {
        captured_logs();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "poph-doc-delivery-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("dados")).expect("data folder");
        let mut config = HarnessConfig::default();
        config.data.directory = dir.join("dados");
        config.server.port = 7482;
        config.validate().expect("valid configuration");
        let blobs = config.blobs();
        let clock = Arc::new(AtomicI64::new(1_700_000_000_000));
        let pointer = Arc::clone(&clock);
        let store = Arc::new(
            Store::open(&config)
                .expect("opens the database")
                .with_clock(Arc::new(move || pointer.load(Ordering::SeqCst))),
        );
        let org = store
            .orgs()
            .create(NewOrg {
                name: "Docs Org".to_owned(),
                slug: format!("docs-{label}-{stamp}"),
                config_json: String::new(),
            })
            .expect("creates the org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Attendant".to_owned(),
                    slug: "attendant".to_owned(),
                    ..Default::default()
                },
            )
            .expect("creates the agent");
        if let Some(language) = language {
            store
                .instructions()
                .save(
                    org,
                    agent.id,
                    0,
                    &json!({"tone": {"language": language}}).to_string(),
                    "# Assistant",
                    true,
                )
                .expect("writes the instructions");
        }
        let (url, evo, evo_task) = start_fake_evolution().await;
        let mut channels = Vec::new();
        let conversation = match surface {
            Surface::WhatsApp => {
                let id: IntegrationId = store
                    .create_integration(org, agent.id, "whatsapp".to_owned(), "active".to_owned())
                    .expect("creates the integration")
                    .id
                    .parse()
                    .expect("integration id");
                let client = EvolutionClient::new(
                    ConfigEvolution::new(url, "loja", Secret::new(KEY.to_owned()))
                        .expect("fake Evolution configuration"),
                )
                .expect("fake Evolution client");
                channels.push(EvolutionChannel {
                    org,
                    instance: "loja".to_owned(),
                    integration: id,
                    secret: None,
                    client: Some(client),
                    attachment_limit: ATTACHMENT_CAP,
                });
                store
                    .conversations()
                    .create(
                        org,
                        NewConversation {
                            agent_id: agent.id,
                            integration_id: Some(id),
                            channel: "whatsapp".to_owned(),
                            external_peer: Some(PHONE.to_owned()),
                            target_department: None,
                        },
                    )
                    .expect("creates the WhatsApp conversation")
                    .id
            }
            Surface::Test => {
                store
                    .conversations()
                    .create(
                        org,
                        NewConversation {
                            agent_id: agent.id,
                            integration_id: None,
                            channel: "test".to_owned(),
                            external_peer: None,
                            target_department: None,
                        },
                    )
                    .expect("creates the test conversation")
                    .id
            }
            Surface::Console => {
                store
                    .conversations()
                    .create(
                        org,
                        NewConversation {
                            agent_id: agent.id,
                            integration_id: None,
                            channel: "console".to_owned(),
                            external_peer: None,
                            target_department: None,
                        },
                    )
                    .expect("creates the console conversation")
                    .id
            }
            Surface::Adapter => {
                store
                    .adapter_chat()
                    .create_or_resume(
                        org,
                        agent.id,
                        "email".to_owned(),
                        "thread-1".to_owned(),
                        true,
                    )
                    .expect("creates the adapter conversation")
                    .0
            }
        };
        let case = store
            .cases()
            .by_conversation(org, conversation)
            .expect("reads the Case")
            .expect("the conversation has a Case")
            .id;
        let pdf = fixture("documents/mixed.pdf");
        let written = poph_files::blob::write(&blobs, org, &pdf).expect("writes the original blob");
        let file = store
            .library()
            .create(
                org,
                NewLibraryFile {
                    agent_id: agent.id,
                    name: DOCUMENT_NAME.to_owned(),
                    description: String::new(),
                    mime: "application/pdf".to_owned(),
                    size_bytes: pdf.len() as u64,
                    sha256: written.sha256.clone(),
                    blob_path: format!("{org}/{}", written.sha256),
                },
            )
            .expect("creates the library file");
        let flow = FlowId::generate();
        let revision = RevisionId::generate();
        let conn = rusqlite::Connection::open(store.harness_path()).expect("opens to write");
        conn.execute(
            "INSERT INTO flows (id, org_id, slug, name, description, status, draft_source,
                                 current_revision, version)
             VALUES (?1, ?2, 'proposal', 'Proposal', '', 'active', '', 1, 1)",
            rusqlite::params![flow.to_string(), org.to_string()],
        )
        .expect("inserts the flow");
        conn.execute(
            "INSERT INTO flow_revisions (id, org_id, flow_id, number, source, source_sha256,
                                         definition_json, schema_version, published_at,
                                         published_by, resolutions_json)
             VALUES (?1, ?2, ?3, 1, 'flow()', 'sha', '{}', 1, 1, 'admin_token', '{}')",
            rusqlite::params![revision.to_string(), org.to_string(), flow.to_string()],
        )
        .expect("inserts the revision");
        drop(conn);
        store
            .flow_documents()
            .save(
                org,
                revision,
                vec![NewFlowRevisionDocument {
                    component_id: COMPONENT.to_owned(),
                    file_id: file.id,
                    sha256: written.sha256.clone(),
                    name: DOCUMENT_NAME.to_owned(),
                    fields_json: fields.to_string(),
                }],
            )
            .expect("freezes the document");
        let registry = MetricsRegistry::new();
        let metrics = Arc::new(FlowMetrics::register(&registry).expect("records the metrics"));
        Self {
            store,
            clock,
            org,
            agent: agent.id,
            conversation,
            case,
            flow,
            revision,
            file_id: file.id,
            blobs,
            dir,
            channels,
            evo,
            evo_task,
            metrics,
        }
    }

    fn effects(&self) -> FlowEffects {
        self.effects_with_delays(Duration::from_millis(10), Duration::from_millis(10))
    }

    fn effects_with_delays(
        &self,
        interval: Duration,
        missing_integration_delay: Duration,
    ) -> FlowEffects {
        let mut files = FileConfig::default(&self.blobs);
        files.extractor_path = Some(real_extractor_path());
        FlowEffects::new(
            Arc::clone(&self.store),
            &self.channels,
            self.blobs.clone(),
            Some(Arc::clone(&self.metrics)),
            FlowEffectOptions {
                backoff: Backoff {
                    base: Duration::from_millis(1),
                    factor: 2,
                    cap: Duration::from_millis(5),
                },
                interval,
                missing_integration_delay,
                files: Some(files),
                ..FlowEffectOptions::default()
            },
        )
    }

    fn output(&self) -> WhatsAppOutput {
        WhatsAppOutput::new(
            Arc::clone(&self.store),
            &self.channels,
            self.blobs.clone(),
            WhatsAppOutputOptions {
                backoff: Backoff {
                    base: Duration::from_millis(1),
                    factor: 2,
                    cap: Duration::from_millis(5),
                },
                ..WhatsAppOutputOptions::default()
            },
        )
    }

    fn advance(&self, ms: i64) {
        self.clock.fetch_add(ms, Ordering::SeqCst);
    }

    fn open(&self, effect: TransitionEffect) -> StoredExecution {
        self.store
            .flows()
            .release(self.org, self.agent, self.flow)
            .expect("grants the flow to the agent");
        self.store
            .executions()
            .start_execution(
                self.org,
                ExecutionStart {
                    idempotency_key: None,
                    case: self.case,
                    flow: self.flow,
                    revision: self.revision,
                    actor: EventActor::Agent,
                    actor_ref: Some("test-agent"),
                    jev_decision: None,
                    initial_state: ExecutionState {
                        status: ExecutionStatus::Active,
                        current_node: "collect".to_owned(),
                        data_json: "{}".to_owned(),
                        acting_actors: Vec::new(),
                        result: None,
                        reason: None,
                    },
                    inbound_effects: vec![effect],
                },
            )
            .expect("opens the execution")
    }

    fn case_effects(&self, execution: ExecutionId) -> Vec<FlowEffect> {
        self.store
            .executions()
            .effects(self.org, execution)
            .expect("reads the effects")
    }

    fn events(&self) -> Vec<poph_store::RecordEvent> {
        self.store
            .cases()
            .events(self.org, self.case, None, 100)
            .expect("reads the events")
    }

    fn conversation(&self) -> poph_store::Conversation {
        self.store
            .conversations()
            .get(self.org, self.conversation)
            .expect("reads the conversation")
    }

    fn messages(&self) -> Vec<poph_store::Message> {
        self.store
            .messages()
            .list(self.org, self.conversation, Page::with_limit(50))
            .expect("reads the messages")
    }

    fn pending_outbox(&self) -> Vec<poph_store::OutboxItem> {
        self.store
            .outbox()
            .list_pending(self.org, 100)
            .expect("reads the outbox")
    }

    fn total_outbox(&self) -> i64 {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("opens to count");
        conn.query_row(
            "SELECT COUNT(*) FROM outbox WHERE org_id = ?1",
            rusqlite::params![self.org.to_string()],
            |row| row.get(0),
        )
        .expect("counts the outbox")
    }

    fn total_messages(&self) -> i64 {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("opens to count");
        conn.query_row(
            "SELECT COUNT(*) FROM messages WHERE org_id = ?1",
            rusqlite::params![self.org.to_string()],
            |row| row.get(0),
        )
        .expect("counts the messages")
    }

    fn total_attachments(&self) -> i64 {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("opens to count");
        conn.query_row(
            "SELECT COUNT(*) FROM attachments WHERE org_id = ?1",
            rusqlite::params![self.org.to_string()],
            |row| row.get(0),
        )
        .expect("counts the attachments")
    }

    fn blob_path(&self, sha256: &str) -> PathBuf {
        self.blobs.join(self.org.to_string()).join(sha256)
    }

    fn blob_bytes(&self, sha256: &str) -> Vec<u8> {
        fs::read(self.blob_path(sha256)).expect("reads the blob")
    }

    fn sends(&self) -> Vec<Record> {
        self.evo.records.lock().unwrap().clone()
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        self.evo_task.abort();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn document_fields() -> Value {
    json!([
        {"key": "nome", "label": "Name", "type": "text", "page": 1, "x": 0.1, "y": 0.08, "w": 0.75, "h": 0.08},
        {"key": "data", "label": "Date", "type": "text", "page": 1, "x": 0.1, "y": 0.2, "w": 0.5, "h": 0.06},
        {"key": "valor", "label": "Amount", "type": "text", "page": 1, "x": 0.1, "y": 0.3, "w": 0.4, "h": 0.06},
        {"key": "ciente", "label": "Aware", "type": "text", "page": 1, "x": 0.1, "y": 0.4, "w": 0.3, "h": 0.06},
        {"key": "aceite", "label": "Accept", "type": "boolean", "page": 1, "x": 0.1, "y": 0.5, "w": 0.05, "h": 0.03},
        {"key": "observacao", "label": "Note", "type": "text", "page": 1, "x": 0.1, "y": 0.6, "w": 0.4, "h": 0.06}
    ])
}

fn brazilian_values() -> BTreeMap<String, DocumentFieldValue> {
    BTreeMap::from([
        (
            "aceite".to_owned(),
            DocumentFieldValue::Mark { value: true },
        ),
        (
            "ciente".to_owned(),
            DocumentFieldValue::YesNo { value: true },
        ),
        (
            "data".to_owned(),
            DocumentFieldValue::Date {
                value: "2026-12-28".to_owned(),
            },
        ),
        (
            "nome".to_owned(),
            DocumentFieldValue::Text {
                value: "Jos\u{e9} Ant\u{f4}nio".to_owned(),
            },
        ),
        ("observacao".to_owned(), DocumentFieldValue::Blank),
        (
            "valor".to_owned(),
            DocumentFieldValue::Number {
                value: "1234.5".to_owned(),
            },
        ),
    ])
}

fn english_values() -> BTreeMap<String, DocumentFieldValue> {
    BTreeMap::from([
        (
            "aceite".to_owned(),
            DocumentFieldValue::Mark { value: false },
        ),
        (
            "ciente".to_owned(),
            DocumentFieldValue::YesNo { value: false },
        ),
        (
            "data".to_owned(),
            DocumentFieldValue::Date {
                value: "2026-12-28".to_owned(),
            },
        ),
        (
            "nome".to_owned(),
            DocumentFieldValue::Text {
                value: "Ada Lovelace".to_owned(),
            },
        ),
        ("observacao".to_owned(), DocumentFieldValue::Blank),
        (
            "valor".to_owned(),
            DocumentFieldValue::Number {
                value: "1234.5".to_owned(),
            },
        ),
    ])
}

fn document_effect(
    document: FileId,
    message: Option<&str>,
    values: BTreeMap<String, DocumentFieldValue>,
) -> TransitionEffect {
    let payload = poph_flows::ir::send_document_payload_json(
        COMPONENT,
        &document.to_string(),
        message,
        &values,
    );
    let digest = poph_flows::sha256_of_source(&payload);
    effect_of_transition(&ProducedEffect {
        key: format!("component:{COMPONENT}:{}", &digest[..16]),
        no: format!("component:{COMPONENT}"),
        index: 0,
        effect: Effect::SendDocument {
            component: COMPONENT.to_owned(),
            document: document.to_string(),
            message: message.map(str::to_owned),
            values,
        },
    })
}

fn extracted_text(pdf: &[u8]) -> String {
    poph_files::readers::extract("pdf", pdf, 20_000)
        .expect("extracts the PDF text")
        .text
}

#[tokio::test]
async fn whatsapp_receives_the_filled_document_formatted_in_portuguese() {
    let scenario =
        Scenario::fresh("wa-pt", Surface::WhatsApp, Some("pt-BR"), document_fields()).await;
    let opened = scenario.open(document_effect(
        scenario.file_id,
        Some("Here is your proposal."),
        brazilian_values(),
    ));
    let execution = opened.execution.id;
    let report = scenario
        .effects()
        .cycle_for_org(scenario.org)
        .await
        .expect("cycle");
    assert_eq!(report.sent, 1, "{report:?}");
    let effect = &scenario.case_effects(execution)[0];
    assert_eq!(effect.state, EffectState::Sent);

    let messages = scenario.messages();
    assert_eq!(messages.len(), 1, "{messages:?}");
    let message = &messages[0];
    assert_eq!(message.text, "Here is your proposal.");
    assert_eq!(message.direction.as_text(), "out");
    assert_eq!(message.role.as_text(), "assistant");
    let attachment_ids: Vec<String> =
        serde_json::from_str(&message.attachments_json).expect("attachment ids");
    assert_eq!(attachment_ids.len(), 1);
    let attachments = scenario
        .store
        .messages()
        .attachments(scenario.org, message.id)
        .expect("reads the attachments");
    assert_eq!(attachments.len(), 1);
    let attachment = &attachments[0];
    assert_eq!(attachment.id.to_string(), attachment_ids[0]);
    assert_eq!(attachment.name, DOCUMENT_NAME);
    assert_eq!(attachment.mime, "application/pdf");
    assert_eq!(
        attachment.size_bytes,
        scenario.blob_bytes(&attachment.sha256).len() as u64
    );

    let pdf = scenario.blob_bytes(&attachment.sha256);
    let text = extracted_text(&pdf);
    assert!(text.contains("Jos\u{e9} Ant\u{f4}nio"), "{text}");
    assert!(text.contains("28/12/2026"), "{text}");
    assert!(text.contains("1234,5"), "{text}");
    assert!(
        text.contains(&format_yes_no(true, PromptLocale::PtBr)),
        "{text}"
    );

    let pending = scenario.pending_outbox();
    assert_eq!(pending.len(), 1, "{pending:?}");
    assert_eq!(pending[0].kind, "file");
    let payload: Value = serde_json::from_str(&pending[0].content_json).expect("outbox payload");
    assert_eq!(
        payload["blob_ref"],
        json!(format!("{}/{}", scenario.org, attachment.sha256))
    );
    assert_eq!(payload["name"], json!(DOCUMENT_NAME));
    assert_eq!(payload["mime"], json!("application/pdf"));
    assert_eq!(payload["size_bytes"], json!(attachment.size_bytes));
    assert_eq!(payload["sha256"], json!(attachment.sha256));
    assert_eq!(payload["caption"], json!("Here is your proposal."));

    let output = scenario.output();
    let sent = output.cycle().await.expect("outbox cycle");
    assert_eq!(sent.sent, 1, "{sent:?}");
    let records = scenario.sends();
    assert_eq!(records.len(), 1, "{records:?}");
    assert_eq!(records[0].route, "sendMedia");
    let body = &records[0].body;
    assert_eq!(body["mediatype"], json!("document"));
    assert_eq!(body["mimetype"], json!("application/pdf"));
    assert_eq!(body["fileName"], json!(DOCUMENT_NAME));
    assert_eq!(body["caption"], json!("Here is your proposal."));
    assert_eq!(body["number"], json!(PHONE));
    let media = base64::engine::general_purpose::STANDARD
        .decode(body["media"].as_str().expect("media field"))
        .expect("decodes media");
    assert_eq!(media, pdf);
    assert_eq!(scenario.total_messages(), 1);
    assert_eq!(scenario.total_attachments(), 1);
    let events = scenario.events();
    assert!(
        events
            .iter()
            .any(|event| event.kind == RecordEventKind::EffectSent),
        "{events:?}"
    );
}

#[tokio::test]
async fn test_chat_receives_the_filled_document_formatted_in_english_without_outbox() {
    let scenario =
        Scenario::fresh("test-en", Surface::Test, Some("en-US"), document_fields()).await;
    let opened = scenario.open(document_effect(
        scenario.file_id,
        Some("Your document is ready."),
        english_values(),
    ));
    let execution = opened.execution.id;
    let report = scenario
        .effects()
        .cycle_for_org(scenario.org)
        .await
        .expect("cycle");
    assert_eq!(report.sent, 1, "{report:?}");
    assert_eq!(scenario.case_effects(execution)[0].state, EffectState::Sent);

    let messages = scenario.messages();
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert_eq!(messages[0].text, "Your document is ready.");
    let attachments = scenario
        .store
        .messages()
        .attachments(scenario.org, messages[0].id)
        .expect("reads the attachments");
    assert_eq!(attachments.len(), 1);
    let attachment = &attachments[0];
    assert_eq!(attachment.name, DOCUMENT_NAME);
    assert_eq!(attachment.mime, "application/pdf");
    let pdf = scenario.blob_bytes(&attachment.sha256);
    let text = extracted_text(&pdf);
    assert!(text.contains("Ada Lovelace"), "{text}");
    assert!(text.contains("12/28/2026"), "{text}");
    assert!(text.contains("1234.5"), "{text}");
    assert!(
        text.contains(&format_yes_no(false, PromptLocale::En)),
        "{text}"
    );
    assert_eq!(scenario.total_outbox(), 0, "test chat has no outbox item");
    assert!(scenario.pending_outbox().is_empty());
    let events = format!("{:?}", scenario.events());
    assert!(events.contains("EffectSent"), "{events}");
}

#[tokio::test]
async fn delivery_waits_for_the_assistant_turn_to_finish() {
    let scenario = Scenario::fresh(
        "wait-turn",
        Surface::WhatsApp,
        Some("pt-BR"),
        document_fields(),
    )
    .await;
    scenario.open(document_effect(scenario.file_id, None, brazilian_values()));
    let turn = scenario
        .store
        .turns()
        .start(scenario.org, scenario.conversation, Some(scenario.agent))
        .expect("opens the turn");
    let effects = scenario.effects_with_delays(Duration::from_millis(10), Duration::from_secs(30));
    let report = effects.cycle_for_org(scenario.org).await.expect("cycle");
    assert_eq!(report.deferred, 1, "{report:?}");
    assert_eq!(report.sent, 0);
    assert_eq!(scenario.total_messages(), 0);
    assert_eq!(scenario.total_outbox(), 0);
    let queue = scenario.case_effects(
        scenario
            .store
            .executions()
            .active_of_case(scenario.org, scenario.case)
            .expect("reads active execution")
            .expect("active execution")
            .id,
    );
    assert_eq!(queue[0].state, EffectState::Pending);
    assert_eq!(queue[0].attempts, 0, "waiting does not consume an attempt");

    scenario
        .store
        .turns()
        .finalise(
            scenario.org,
            turn.id,
            poph_store::TurnFinalization {
                state: Some(TurnState::Completed),
                ..Default::default()
            },
        )
        .expect("finalises the turn");
    scenario.advance(50);
    let report = effects.cycle_for_org(scenario.org).await.expect("cycle");
    assert_eq!(report.sent, 1, "{report:?}");
    assert_eq!(scenario.total_messages(), 1);
    assert_eq!(scenario.total_outbox(), 1);
}

#[tokio::test]
async fn delivers_to_transferred_and_flow_closed_conversations() {
    let transferred = Scenario::fresh(
        "transferred",
        Surface::WhatsApp,
        Some("pt-BR"),
        document_fields(),
    )
    .await;
    transferred
        .store
        .conversations()
        .transfer(
            transferred.org,
            transferred.conversation,
            None,
            Some("flow".to_owned()),
            "{}".to_owned(),
        )
        .expect("transfers the conversation");
    transferred.open(document_effect(
        transferred.file_id,
        None,
        brazilian_values(),
    ));
    let report = transferred
        .effects()
        .cycle_for_org(transferred.org)
        .await
        .expect("cycle");
    assert_eq!(report.sent, 1, "{report:?}");
    assert_eq!(
        transferred.conversation().status,
        ConversationStatus::Transferred
    );
    assert_eq!(transferred.total_messages(), 1);
    assert_eq!(transferred.total_outbox(), 1);

    let closed = Scenario::fresh(
        "flow-closed",
        Surface::WhatsApp,
        Some("pt-BR"),
        document_fields(),
    )
    .await;
    closed.open(document_effect(closed.file_id, None, brazilian_values()));
    let conn =
        rusqlite::Connection::open(closed.store.harness_path()).expect("opens to close by flow");
    conn.execute(
        "UPDATE conversations SET status = 'closed', version = version + 1, updated_at = ?3
          WHERE org_id = ?1 AND id = ?2",
        rusqlite::params![
            closed.org.to_string(),
            closed.conversation.to_string(),
            1_700_000_000_500i64
        ],
    )
    .expect("closes the conversation by flow");
    conn.execute(
        "UPDATE cases SET status = 'closed', closed_at = ?3, closed_by = 'flow',
                closed_reason = 'end of the flow', version = version + 1
          WHERE org_id = ?1 AND id = ?2",
        rusqlite::params![
            closed.org.to_string(),
            closed.case.to_string(),
            1_700_000_000_500i64
        ],
    )
    .expect("closes the case by flow");
    drop(conn);
    let report = closed
        .effects()
        .cycle_for_org(closed.org)
        .await
        .expect("cycle");
    assert_eq!(report.sent, 1, "{report:?}");
    assert_eq!(closed.conversation().status, ConversationStatus::Closed);
    assert_eq!(closed.total_messages(), 1);
    assert_eq!(closed.total_outbox(), 1);
    let current = closed
        .store
        .cases()
        .get(closed.org, closed.case)
        .expect("reads the case");
    assert_eq!(current.closed_by, Some(ClosedBy::Flow));
}

#[tokio::test]
async fn does_not_deliver_to_a_conversation_closed_by_a_person() {
    let scenario = Scenario::fresh(
        "person-closed",
        Surface::WhatsApp,
        Some("pt-BR"),
        document_fields(),
    )
    .await;
    let opened = scenario.open(document_effect(scenario.file_id, None, brazilian_values()));
    let execution = opened.execution.id;
    let version = scenario.conversation().version;
    scenario
        .store
        .conversations()
        .close_audited(
            scenario.org,
            scenario.conversation,
            version,
            "attendant-1".to_owned(),
        )
        .expect("closes the conversation");
    let report = scenario
        .effects()
        .cycle_for_org(scenario.org)
        .await
        .expect("cycle");
    assert_eq!(report.permanent_failures, 1, "{report:?}");
    assert_eq!(report.sent, 0);
    let queue = scenario.case_effects(execution);
    assert_eq!(queue[0].state, EffectState::Failed);
    let reason = queue[0].last_error.clone().unwrap_or_default();
    assert!(reason.contains("closed"), "{reason}");
    assert_eq!(scenario.total_messages(), 0);
    assert_eq!(scenario.total_outbox(), 0);
    assert_eq!(scenario.conversation().status, ConversationStatus::Closed);
}

#[tokio::test]
async fn retrying_after_a_crash_after_recording_sends_one_document() {
    let scenario = Scenario::fresh(
        "crash-after",
        Surface::WhatsApp,
        Some("pt-BR"),
        document_fields(),
    )
    .await;
    let opened = scenario.open(document_effect(
        scenario.file_id,
        Some("Your proposal."),
        brazilian_values(),
    ));
    let execution = opened.execution.id;
    let effects = scenario.effects();
    let first = effects.cycle_for_org(scenario.org).await.expect("cycle");
    assert_eq!(first.sent, 1, "{first:?}");
    let effect_id = scenario.case_effects(execution)[0].id;
    let pending = scenario.pending_outbox();
    assert_eq!(pending.len(), 1);
    let outbox_id = pending[0].id;
    let attachment_sha: String = {
        let conn =
            rusqlite::Connection::open(scenario.store.harness_path()).expect("opens to read");
        conn.query_row(
            "SELECT sha256 FROM attachments WHERE org_id = ?1",
            rusqlite::params![scenario.org.to_string()],
            |row| row.get(0),
        )
        .expect("reads the attachment sha")
    };
    let filled = scenario.blob_bytes(&attachment_sha);

    scenario
        .store
        .effects()
        .fail_send(scenario.org, effect_id, "simulated crash", false, None)
        .expect("simulates a crash before confirm");
    scenario.advance(50);
    let second = effects.cycle_for_org(scenario.org).await.expect("cycle");
    assert_eq!(second.sent, 1, "{second:?}");
    assert_eq!(scenario.case_effects(execution)[0].state, EffectState::Sent);
    assert_eq!(scenario.case_effects(execution)[0].attempts, 2);
    assert_eq!(scenario.total_messages(), 1, "one message only");
    assert_eq!(scenario.total_attachments(), 1, "one attachment only");
    assert_eq!(scenario.total_outbox(), 1, "one outbox item only");
    assert_eq!(scenario.pending_outbox()[0].id, outbox_id);
    assert_eq!(scenario.blob_bytes(&attachment_sha), filled);
    let blobs: Vec<_> = fs::read_dir(scenario.blobs.join(scenario.org.to_string()))
        .expect("lists the org blobs")
        .collect();
    assert_eq!(blobs.len(), 2, "original and one filled document blob");

    let sent = scenario.output().cycle().await.expect("outbox cycle");
    assert_eq!(sent.sent, 1, "{sent:?}");
    let records = scenario.sends();
    assert_eq!(records.len(), 1, "{records:?}");
    assert_eq!(records[0].route, "sendMedia");
    let again = scenario
        .output()
        .cycle()
        .await
        .expect("second outbox cycle");
    assert_eq!(again.sent, 0);
    assert_eq!(scenario.sends().len(), 1, "the document goes out once");
}

#[tokio::test]
async fn retrying_after_a_crash_before_recording_sends_one_document() {
    let scenario = Scenario::fresh(
        "crash-before",
        Surface::WhatsApp,
        Some("pt-BR"),
        document_fields(),
    )
    .await;
    let opened = scenario.open(document_effect(scenario.file_id, None, brazilian_values()));
    let execution = opened.execution.id;
    let effect_id = scenario.case_effects(execution)[0].id;
    scenario
        .store
        .effects()
        .start_send(scenario.org, effect_id)
        .expect("marks the attempt before the crash");
    assert_eq!(scenario.total_messages(), 0);
    assert_eq!(scenario.total_outbox(), 0);
    scenario.advance(50);
    let report = scenario
        .effects()
        .cycle_for_org(scenario.org)
        .await
        .expect("cycle");
    assert_eq!(report.sent, 1, "{report:?}");
    assert_eq!(scenario.total_messages(), 1);
    assert_eq!(scenario.total_attachments(), 1);
    assert_eq!(scenario.total_outbox(), 1);
    let sent = scenario.output().cycle().await.expect("outbox cycle");
    assert_eq!(sent.sent, 1, "{sent:?}");
    assert_eq!(scenario.sends().len(), 1);
}

#[tokio::test]
async fn text_does_not_fit_fails_once_without_customer_data() {
    let scenario = Scenario::fresh(
        "too-big",
        Surface::WhatsApp,
        Some("pt-BR"),
        json!([
            {"key": "nome", "label": "Name", "type": "text", "page": 1, "x": 0.1, "y": 0.1, "w": 0.01, "h": 0.005}
        ]),
    )
    .await;
    let secret = "SECRET-CUSTOMER-75984123577";
    let values = BTreeMap::from([(
        "nome".to_owned(),
        DocumentFieldValue::Text {
            value: format!("{secret} with a long text that cannot fit"),
        },
    )]);
    let opened = scenario.open(document_effect(scenario.file_id, None, values));
    let execution = opened.execution.id;
    let logs = captured_logs();
    let report = scenario
        .effects()
        .cycle_for_org(scenario.org)
        .await
        .expect("cycle");
    assert_eq!(report.permanent_failures, 1, "{report:?}");
    assert_eq!(report.sent, 0);
    let queue = scenario.case_effects(execution);
    assert_eq!(queue[0].state, EffectState::Failed);
    assert_eq!(queue[0].attempts, 1, "permanent failure is not retried");
    let reason = queue[0].last_error.clone().unwrap_or_default();
    assert!(reason.contains("text_does_not_fit"), "{reason}");
    assert!(reason.contains("nome"), "{reason}");
    assert!(!reason.contains(secret), "{reason}");
    assert_eq!(scenario.total_messages(), 0);
    assert_eq!(scenario.total_outbox(), 0);
    assert_eq!(scenario.total_attachments(), 0);
    let events = format!("{:?}", scenario.events());
    assert!(!events.contains(secret), "{events}");
    let log_text = String::from_utf8_lossy(&logs.lock().unwrap()).to_string();
    assert!(!log_text.contains(secret), "{log_text}");

    scenario.advance(50);
    let again = scenario
        .effects()
        .cycle_for_org(scenario.org)
        .await
        .expect("cycle");
    assert_eq!(
        again,
        poph_server::flow_effects::FlowEffectReport::default()
    );
    assert_eq!(scenario.case_effects(execution)[0].attempts, 1);
}

#[tokio::test]
async fn channel_without_file_support_fails_with_a_clear_reason() {
    let adapter = Scenario::fresh(
        "adapter-no-file",
        Surface::Adapter,
        Some("pt-BR"),
        document_fields(),
    )
    .await;
    let opened = adapter.open(document_effect(adapter.file_id, None, brazilian_values()));
    let execution = opened.execution.id;
    let report = adapter
        .effects()
        .cycle_for_org(adapter.org)
        .await
        .expect("cycle");
    assert_eq!(report.permanent_failures, 1, "{report:?}");
    let queue = adapter.case_effects(execution);
    assert_eq!(queue[0].state, EffectState::Failed);
    assert_eq!(queue[0].last_error.as_deref(), Some(NO_FILE_CHANNEL_REASON));
    assert!(NO_FILE_CHANNEL_REASON.contains("file_out"));
    assert_eq!(adapter.total_messages(), 0);
    assert_eq!(adapter.total_outbox(), 0);
    assert!(adapter.events().iter().any(|event| {
        event.kind == RecordEventKind::EffectFailed && event.payload_json.contains("file_out")
    }));

    let console = Scenario::fresh(
        "console-no-file",
        Surface::Console,
        Some("pt-BR"),
        document_fields(),
    )
    .await;
    let opened = console.open(document_effect(console.file_id, None, brazilian_values()));
    let execution = opened.execution.id;
    let report = console
        .effects()
        .cycle_for_org(console.org)
        .await
        .expect("cycle");
    assert_eq!(report.permanent_failures, 1, "{report:?}");
    assert_eq!(
        console.case_effects(execution)[0].last_error.as_deref(),
        Some(NO_FILE_CHANNEL_REASON)
    );
    assert_eq!(console.total_messages(), 0);
    assert_eq!(console.total_outbox(), 0);
}
