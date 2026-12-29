use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use poph_agent::Backoff;
use poph_files::FileConfig;
use poph_flows::ProducedEffect;
use poph_flows::ir::{DocumentFieldValue, Effect};
use poph_server::ServerState;
use poph_server::document_delivery::{
    ChannelCapability, NO_FILE_CHANNEL_REASON, NO_PUBLIC_BASE_REASON,
};
use poph_server::document_text::format_yes_no;
use poph_server::evolution::EvolutionChannel;
use poph_server::flow_effects::{FlowEffectOptions, FlowEffects, effect_of_transition};
use poph_server::flow_metrics::FlowMetrics;
use poph_store::{
    ExecutionStart, ExecutionState, NewAgent, NewConversation, NewFlowRevisionDocument,
    NewLibraryFile, NewOrg, Page, Store, TransitionEffect,
};
use poph_types::config::DocumentsConfig;
use poph_types::{
    AgentId, ConversationId, EffectState, EventActor, ExecutionId, FileId, FlowId, HarnessConfig,
    IntegrationId, OrgId, PromptLocale, RecordId, Registry as MetricsRegistry, RevisionId,
};
use serde_json::{Value, json};

const CLOCK: i64 = 1_798_459_200_000;
const DAY_MS: i64 = 86_400_000;
const PHONE: &str = "5521999990001";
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Surface {
    WhatsApp,
    Adapter,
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
    metrics: Arc<FlowMetrics>,
    documents: DocumentsConfig,
    base: String,
    server: tokio::task::JoinHandle<()>,
}

impl Scenario {
    async fn fresh(
        label: &str,
        surface: Surface,
        language: Option<&str>,
        fields: Value,
        with_base: bool,
        ttl_days: u32,
    ) -> Self {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "poph-doc-link-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("dados")).expect("data folder");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral listener");
        let address = listener.local_addr().expect("listener address");
        let base = format!("http://{address}");
        let mut config = HarnessConfig::default();
        config.data.directory = dir.join("dados");
        config.server.port = 7482;
        config.documents.link_ttl_days = ttl_days;
        if with_base {
            config.documents.public_base_url = base.clone();
        }
        config.validate().expect("valid configuration");
        let blobs = config.blobs();
        let clock = Arc::new(AtomicI64::new(CLOCK));
        let pointer = Arc::clone(&clock);
        let store = Arc::new(
            Store::open(&config)
                .expect("opens the database")
                .with_clock(Arc::new(move || pointer.load(Ordering::SeqCst))),
        );
        let state = ServerState::new(Arc::clone(&store), config.clone()).expect("server state");
        let router = poph_server::api::document_links::routes().with_state(state);
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        let org = store
            .orgs()
            .create(NewOrg {
                name: "Docs Links Org".to_owned(),
                slug: format!("docs-links-{label}-{stamp}"),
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
        let conversation = match surface {
            Surface::WhatsApp => {
                let id: IntegrationId = store
                    .create_integration(org, agent.id, "whatsapp".to_owned(), "active".to_owned())
                    .expect("creates the integration")
                    .id
                    .parse()
                    .expect("integration id");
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
            metrics,
            documents: config.documents.clone(),
            base,
            server,
        }
    }

    fn effects(&self, capability: Option<ChannelCapability>) -> FlowEffects {
        let mut files = FileConfig::default(&self.blobs);
        files.extractor_path = Some(real_extractor_path());
        let mut options = FlowEffectOptions {
            backoff: Backoff {
                base: Duration::from_millis(1),
                factor: 2,
                cap: Duration::from_millis(5),
            },
            missing_integration_delay: Duration::from_millis(10),
            files: Some(files),
            documents: self.documents.clone(),
            ..FlowEffectOptions::default()
        };
        options.channel_capability = capability;
        FlowEffects::new(
            Arc::clone(&self.store),
            Vec::<EvolutionChannel>::new(),
            self.blobs.clone(),
            Some(Arc::clone(&self.metrics)),
            options,
        )
    }

    fn advance(&self, ms: i64) {
        self.clock.fetch_add(ms, Ordering::SeqCst);
    }

    fn open(&self, effect: TransitionEffect) -> ExecutionId {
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
                        status: poph_types::ExecutionStatus::Active,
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
            .execution
            .id
    }

    fn case_effects(&self, execution: ExecutionId) -> Vec<poph_store::FlowEffect> {
        self.store
            .executions()
            .effects(self.org, execution)
            .expect("reads the effects")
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

    fn count(&self, table: &str) -> i64 {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("opens to count");
        conn.query_row(
            &format!("SELECT COUNT(*) FROM {table} WHERE org_id = ?1"),
            rusqlite::params![self.org.to_string()],
            |row| row.get(0),
        )
        .expect("counts the rows")
    }

    fn outbox_message_id(&self) -> String {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("opens to read");
        conn.query_row(
            "SELECT message_id FROM outbox WHERE org_id = ?1 ORDER BY created_at, id LIMIT 1",
            rusqlite::params![self.org.to_string()],
            |row| row.get(0),
        )
        .expect("reads the outbox message")
    }

    fn blob_bytes(&self, sha256: &str) -> Vec<u8> {
        fs::read(self.blobs.join(self.org.to_string()).join(sha256)).expect("reads the blob")
    }

    async fn get(&self, path: &str) -> reqwest::Response {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .expect("HTTP client");
        let url = format!("{}{path}", self.base);
        let mut last = None;
        for _ in 0..100 {
            match client.get(&url).send().await {
                Ok(response) => return response,
                Err(error) => {
                    last = Some(error);
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            }
        }
        panic!("request to {url} failed: {last:?}");
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        self.server.abort();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn file_capability() -> ChannelCapability {
    ChannelCapability {
        file_out: true,
        max_attachment_bytes: 10 * 1024 * 1024,
        accepted_types: vec!["application/pdf".to_owned()],
    }
}

fn link_only_capability() -> ChannelCapability {
    ChannelCapability {
        file_out: false,
        ..file_capability()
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

fn link_code(text: &str, base: &str) -> String {
    let prefix = format!("{base}/d/");
    let start = text.find(&prefix).expect("message contains the link") + prefix.len();
    let code: String = text[start..]
        .chars()
        .take_while(|character| character.is_ascii_hexdigit())
        .collect();
    assert_eq!(code.len(), 64, "the link code has 256 bits in hex");
    code
}

async fn assert_link_opens_the_document(scenario: &Scenario, text: &str, locale: PromptLocale) {
    let code = link_code(text, &scenario.base);
    let response = scenario.get(&format!("/d/{code}")).await;
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok()),
        Some("application/pdf")
    );
    let pdf = response.bytes().await.expect("PDF body").to_vec();
    let extracted = extracted_text(&pdf);
    assert!(extracted.contains("Jos\u{e9} Ant\u{f4}nio"), "{extracted}");
    assert!(extracted.contains("28/12/2026"), "{extracted}");
    assert!(extracted.contains("1234,5"), "{extracted}");
    assert!(
        extracted.contains(&format_yes_no(true, locale)),
        "{extracted}"
    );
    assert_eq!(scenario.count("document_links"), 1);
}

#[tokio::test]
async fn adapter_conversation_receives_a_document_link_that_opens_the_pdf() {
    let scenario = Scenario::fresh(
        "adapter-pt",
        Surface::Adapter,
        Some("pt-BR"),
        document_fields(),
        true,
        7,
    )
    .await;
    let execution = scenario.open(document_effect(
        scenario.file_id,
        Some("Your proposal is ready."),
        brazilian_values(),
    ));
    let report = scenario
        .effects(None)
        .cycle_for_org(scenario.org)
        .await
        .expect("cycle");
    assert_eq!(report.sent, 1, "{report:?}");
    assert_eq!(scenario.case_effects(execution)[0].state, EffectState::Sent);

    let messages = scenario.messages();
    assert_eq!(messages.len(), 1, "{messages:?}");
    let message = &messages[0];
    assert_eq!(message.direction.as_text(), "out");
    assert_eq!(message.role.as_text(), "assistant");
    let code = link_code(&message.text, &scenario.base);
    let expected = format!(
        "Your proposal is ready.\nAbra se\u{75} documento: {}/d/{code} (dispon\u{ed}vel at\u{e9} 04/01)",
        scenario.base
    );
    assert_eq!(message.text, expected);

    let links = scenario.count("document_links");
    assert_eq!(links, 1);
    let conn = rusqlite::Connection::open(scenario.store.harness_path()).expect("opens to read");
    let (stored_hash, created_at, expires_at): (String, i64, i64) = conn
        .query_row(
            "SELECT code_hash, created_at, expires_at FROM document_links WHERE org_id = ?1",
            rusqlite::params![scenario.org.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("reads the link");
    assert_eq!(
        stored_hash,
        poph_server::api::document_links::hash_code(&code)
    );
    assert_ne!(stored_hash, code);
    assert_eq!(created_at, CLOCK);
    assert_eq!(expires_at - created_at, 7 * DAY_MS);
    drop(conn);

    let attachments = scenario
        .store
        .messages()
        .attachments(scenario.org, message.id)
        .expect("reads the attachments");
    assert_eq!(attachments.len(), 1);
    let attachment = &attachments[0];
    assert_eq!(attachment.name, DOCUMENT_NAME);
    assert_eq!(attachment.mime, "application/pdf");
    assert_eq!(scenario.count("outbox"), 0);
    let history = scenario
        .store
        .adapter_chat()
        .history(scenario.org, scenario.conversation, None, 50)
        .expect("adapter history");
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].role, "assistant");
    assert_eq!(history[0].text, expected);
    assert_eq!(scenario.count("adapter_message_keys"), 1);

    let pdf = scenario.blob_bytes(&attachment.sha256);
    let response = scenario.get(&format!("/d/{code}")).await;
    let served = response.bytes().await.expect("PDF body").to_vec();
    assert_eq!(served, pdf);
    assert_link_opens_the_document(&scenario, &message.text, PromptLocale::PtBr).await;
}

#[tokio::test]
async fn document_link_without_element_text_uses_the_assistant_language() {
    let english = Scenario::fresh(
        "adapter-en",
        Surface::Adapter,
        Some("en-US"),
        document_fields(),
        true,
        7,
    )
    .await;
    let execution = english.open(document_effect(english.file_id, None, english_values()));
    let report = english
        .effects(None)
        .cycle_for_org(english.org)
        .await
        .expect("cycle");
    assert_eq!(report.sent, 1, "{report:?}");
    assert_eq!(english.case_effects(execution)[0].state, EffectState::Sent);
    let messages = english.messages();
    assert_eq!(messages.len(), 1);
    let code = link_code(&messages[0].text, &english.base);
    assert_eq!(
        messages[0].text,
        format!(
            "Open your document: {}/d/{code} (available until 01/04)",
            english.base
        )
    );
    let attachments = english
        .store
        .messages()
        .attachments(english.org, messages[0].id)
        .expect("reads the attachments");
    assert_eq!(attachments.len(), 1);
    let extracted = extracted_text(&english.blob_bytes(&attachments[0].sha256));
    assert!(extracted.contains("Ada Lovelace"), "{extracted}");
    assert!(extracted.contains("12/28/2026"), "{extracted}");
    assert!(extracted.contains("1234.5"), "{extracted}");
    assert!(
        extracted.contains(&format_yes_no(false, PromptLocale::En)),
        "{extracted}"
    );
    let response = english.get(&format!("/d/{code}")).await;
    assert_eq!(response.status(), reqwest::StatusCode::OK);

    let portuguese = Scenario::fresh(
        "adapter-pt-no-text",
        Surface::Adapter,
        Some("pt-BR"),
        document_fields(),
        true,
        7,
    )
    .await;
    portuguese.open(document_effect(
        portuguese.file_id,
        None,
        brazilian_values(),
    ));
    let report = portuguese
        .effects(None)
        .cycle_for_org(portuguese.org)
        .await
        .expect("cycle");
    assert_eq!(report.sent, 1, "{report:?}");
    let messages = portuguese.messages();
    assert_eq!(messages.len(), 1);
    let code = link_code(&messages[0].text, &portuguese.base);
    assert_eq!(
        messages[0].text,
        format!(
            "Abra se\u{75} documento: {}/d/{code} (dispon\u{ed}vel at\u{e9} 04/01)",
            portuguese.base
        )
    );
}

#[tokio::test]
async fn document_link_is_used_when_the_channel_lacks_file_output() {
    let scenario = Scenario::fresh(
        "no-file-out",
        Surface::WhatsApp,
        Some("pt-BR"),
        document_fields(),
        true,
        7,
    )
    .await;
    let execution = scenario.open(document_effect(
        scenario.file_id,
        Some("Your proposal is ready."),
        brazilian_values(),
    ));
    let report = scenario
        .effects(Some(link_only_capability()))
        .cycle_for_org(scenario.org)
        .await
        .expect("cycle");
    assert_eq!(report.sent, 1, "{report:?}");
    assert_eq!(scenario.case_effects(execution)[0].state, EffectState::Sent);

    let messages = scenario.messages();
    assert_eq!(messages.len(), 1, "{messages:?}");
    let message = &messages[0];
    let code = link_code(&message.text, &scenario.base);
    let expected = format!(
        "Your proposal is ready.\nAbra se\u{75} documento: {}/d/{code} (dispon\u{ed}vel at\u{e9} 04/01)",
        scenario.base
    );
    assert_eq!(message.text, expected);

    let pending = scenario.pending_outbox();
    assert_eq!(pending.len(), 1, "{pending:?}");
    assert_eq!(pending[0].kind, "text");
    let payload: Value = serde_json::from_str(&pending[0].content_json).expect("outbox payload");
    assert_eq!(payload["text"], json!(expected));
    assert_eq!(scenario.outbox_message_id(), message.id.to_string());
    assert_eq!(scenario.count("document_links"), 1);
    assert_eq!(scenario.count("attachments"), 1);
    assert_link_opens_the_document(&scenario, &message.text, PromptLocale::PtBr).await;
}

#[tokio::test]
async fn document_link_is_used_when_the_pdf_exceeds_the_channel_limit() {
    let scenario = Scenario::fresh(
        "over-limit",
        Surface::WhatsApp,
        Some("pt-BR"),
        document_fields(),
        true,
        7,
    )
    .await;
    scenario.open(document_effect(scenario.file_id, None, brazilian_values()));
    let capability = ChannelCapability {
        file_out: true,
        max_attachment_bytes: 1,
        accepted_types: vec!["application/pdf".to_owned()],
    };
    let report = scenario
        .effects(Some(capability))
        .cycle_for_org(scenario.org)
        .await
        .expect("cycle");
    assert_eq!(report.sent, 1, "{report:?}");
    let messages = scenario.messages();
    assert_eq!(messages.len(), 1);
    assert!(messages[0].text.contains("/d/"), "{}", messages[0].text);
    assert!(scenario.pending_outbox()[0].kind == "text");
    assert_link_opens_the_document(&scenario, &messages[0].text, PromptLocale::PtBr).await;
}

#[tokio::test]
async fn document_link_is_used_when_the_channel_rejects_the_type() {
    let scenario = Scenario::fresh(
        "rejected-type",
        Surface::WhatsApp,
        Some("pt-BR"),
        document_fields(),
        true,
        7,
    )
    .await;
    scenario.open(document_effect(scenario.file_id, None, brazilian_values()));
    let capability = ChannelCapability {
        file_out: true,
        max_attachment_bytes: 10 * 1024 * 1024,
        accepted_types: vec!["image/png".to_owned()],
    };
    let report = scenario
        .effects(Some(capability))
        .cycle_for_org(scenario.org)
        .await
        .expect("cycle");
    assert_eq!(report.sent, 1, "{report:?}");
    let messages = scenario.messages();
    assert_eq!(messages.len(), 1);
    assert!(messages[0].text.contains("/d/"), "{}", messages[0].text);
    assert_eq!(scenario.pending_outbox()[0].kind, "text");
    assert_link_opens_the_document(&scenario, &messages[0].text, PromptLocale::PtBr).await;
}

#[tokio::test]
async fn document_with_file_output_keeps_receiving_the_file() {
    let scenario = Scenario::fresh(
        "file-out",
        Surface::WhatsApp,
        Some("pt-BR"),
        document_fields(),
        true,
        7,
    )
    .await;
    scenario.open(document_effect(
        scenario.file_id,
        Some("Your proposal is ready."),
        brazilian_values(),
    ));
    let report = scenario
        .effects(Some(file_capability()))
        .cycle_for_org(scenario.org)
        .await
        .expect("cycle");
    assert_eq!(report.sent, 1, "{report:?}");
    let messages = scenario.messages();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].text, "Your proposal is ready.");
    assert!(!messages[0].text.contains("/d/"));
    assert_eq!(scenario.count("document_links"), 0);
    assert_eq!(scenario.count("attachments"), 1);
    let attachments = scenario
        .store
        .messages()
        .attachments(scenario.org, messages[0].id)
        .expect("reads the attachments");
    assert_eq!(attachments.len(), 1);
    let extracted = extracted_text(&scenario.blob_bytes(&attachments[0].sha256));
    assert!(extracted.contains("Jos\u{e9} Ant\u{f4}nio"), "{extracted}");
    assert!(extracted.contains("28/12/2026"), "{extracted}");
    let pending = scenario.pending_outbox();
    assert_eq!(pending.len(), 1, "{pending:?}");
    assert_eq!(pending[0].kind, "file");
    let payload: Value = serde_json::from_str(&pending[0].content_json).expect("outbox payload");
    assert_eq!(payload["caption"], json!("Your proposal is ready."));
    assert_eq!(payload["mime"], json!("application/pdf"));
}

#[tokio::test]
async fn repeating_document_link_delivery_creates_one_link_and_one_message() {
    for surface in [Surface::Adapter, Surface::WhatsApp] {
        let label = match surface {
            Surface::Adapter => "repeat-adapter",
            Surface::WhatsApp => "repeat-whatsapp",
        };
        let scenario =
            Scenario::fresh(label, surface, Some("pt-BR"), document_fields(), true, 7).await;
        let execution = scenario.open(document_effect(
            scenario.file_id,
            Some("Your proposal is ready."),
            brazilian_values(),
        ));
        let capability = match surface {
            Surface::Adapter => None,
            Surface::WhatsApp => Some(link_only_capability()),
        };
        let effects = scenario.effects(capability.clone());
        let first = effects.cycle_for_org(scenario.org).await.expect("cycle");
        assert_eq!(first.sent, 1, "{label}: {first:?}");
        let message = scenario.messages()[0].clone();
        let outbox_before = scenario.count("outbox");
        let links_before = scenario.count("document_links");
        assert_eq!(links_before, 1, "{label}");
        let keys_before = scenario.count("adapter_message_keys");

        let effect_id = scenario.case_effects(execution)[0].id;
        scenario
            .store
            .effects()
            .fail_send(scenario.org, effect_id, "simulated crash", false, None)
            .expect("simulates the crash before confirm");
        scenario.advance(50);
        let second = effects.cycle_for_org(scenario.org).await.expect("cycle");
        assert_eq!(second.sent, 1, "{label}: {second:?}");
        let effects_after = scenario.case_effects(execution);
        assert_eq!(effects_after[0].state, EffectState::Sent, "{label}");
        assert_eq!(effects_after[0].attempts, 2, "{label}");
        assert_eq!(scenario.messages().len(), 1, "{label}");
        assert_eq!(scenario.messages()[0].id, message.id, "{label}");
        assert_eq!(scenario.messages()[0].text, message.text, "{label}");
        assert_eq!(scenario.count("document_links"), 1, "{label}");
        assert_eq!(scenario.count("attachments"), 1, "{label}");
        assert_eq!(scenario.count("outbox"), outbox_before, "{label}");
        assert_eq!(
            scenario.count("adapter_message_keys"),
            keys_before,
            "{label}"
        );
        assert_link_opens_the_document(&scenario, &message.text, PromptLocale::PtBr).await;
    }
}

#[tokio::test]
async fn uncertain_document_file_failure_does_not_switch_to_link() {
    let scenario = Scenario::fresh(
        "uncertain-file",
        Surface::WhatsApp,
        Some("pt-BR"),
        document_fields(),
        true,
        7,
    )
    .await;
    let execution = scenario.open(document_effect(
        scenario.file_id,
        Some("Your proposal is ready."),
        brazilian_values(),
    ));
    let first = scenario
        .effects(Some(file_capability()))
        .cycle_for_org(scenario.org)
        .await
        .expect("cycle");
    assert_eq!(first.sent, 1, "{first:?}");
    let message = scenario.messages()[0].clone();
    assert_eq!(message.text, "Your proposal is ready.");
    assert_eq!(scenario.pending_outbox()[0].kind, "file");
    assert_eq!(scenario.count("document_links"), 0);

    let effect_id = scenario.case_effects(execution)[0].id;
    scenario
        .store
        .effects()
        .fail_send(
            scenario.org,
            effect_id,
            "simulated uncertain failure",
            false,
            None,
        )
        .expect("simulates the uncertain failure");
    scenario.advance(50);
    let second = scenario
        .effects(Some(link_only_capability()))
        .cycle_for_org(scenario.org)
        .await
        .expect("cycle");
    assert_eq!(second.sent, 1, "{second:?}");
    let effects = scenario.case_effects(execution);
    assert_eq!(effects[0].state, EffectState::Sent);
    assert_eq!(effects[0].attempts, 2);
    assert_eq!(scenario.messages().len(), 1);
    assert_eq!(scenario.messages()[0].id, message.id);
    assert_eq!(scenario.messages()[0].text, "Your proposal is ready.");
    assert_eq!(scenario.count("document_links"), 0);
    assert_eq!(scenario.count("attachments"), 1);
    assert_eq!(scenario.count("outbox"), 1);
    assert_eq!(scenario.pending_outbox()[0].kind, "file");
}

#[tokio::test]
async fn document_link_without_public_base_fails_with_a_clear_reason() {
    let adapter = Scenario::fresh(
        "no-base-adapter",
        Surface::Adapter,
        Some("pt-BR"),
        document_fields(),
        false,
        7,
    )
    .await;
    let execution = adapter.open(document_effect(adapter.file_id, None, brazilian_values()));
    let report = adapter
        .effects(None)
        .cycle_for_org(adapter.org)
        .await
        .expect("cycle");
    assert_eq!(report.permanent_failures, 1, "{report:?}");
    let queue = adapter.case_effects(execution);
    assert_eq!(queue[0].state, EffectState::Failed);
    assert_eq!(queue[0].last_error.as_deref(), Some(NO_FILE_CHANNEL_REASON));
    let reason = queue[0].last_error.clone().unwrap_or_default();
    assert!(reason.contains("file_out"), "{reason}");
    assert!(reason.contains("public_base_url"), "{reason}");
    assert_eq!(adapter.messages().len(), 0);
    assert_eq!(adapter.count("document_links"), 0);
    assert_eq!(adapter.count("outbox"), 0);
    assert_eq!(adapter.count("attachments"), 0);

    let channel = Scenario::fresh(
        "no-base-channel",
        Surface::WhatsApp,
        Some("pt-BR"),
        document_fields(),
        false,
        7,
    )
    .await;
    let execution = channel.open(document_effect(channel.file_id, None, brazilian_values()));
    let capability = ChannelCapability {
        file_out: true,
        max_attachment_bytes: 1,
        accepted_types: vec!["application/pdf".to_owned()],
    };
    let report = channel
        .effects(Some(capability))
        .cycle_for_org(channel.org)
        .await
        .expect("cycle");
    assert_eq!(report.permanent_failures, 1, "{report:?}");
    let queue = channel.case_effects(execution);
    assert_eq!(queue[0].state, EffectState::Failed);
    assert_eq!(queue[0].last_error.as_deref(), Some(NO_PUBLIC_BASE_REASON));
    let reason = queue[0].last_error.clone().unwrap_or_default();
    assert!(reason.contains("public_base_url"), "{reason}");
    assert_eq!(channel.messages().len(), 0);
    assert_eq!(channel.count("document_links"), 0);
    assert_eq!(channel.count("outbox"), 0);
    assert_eq!(channel.count("attachments"), 0);
}

#[tokio::test]
async fn document_link_uses_the_configured_validity_days() {
    let scenario = Scenario::fresh(
        "custom-ttl",
        Surface::Adapter,
        Some("pt-BR"),
        document_fields(),
        true,
        3,
    )
    .await;
    scenario.open(document_effect(scenario.file_id, None, brazilian_values()));
    let report = scenario
        .effects(None)
        .cycle_for_org(scenario.org)
        .await
        .expect("cycle");
    assert_eq!(report.sent, 1, "{report:?}");
    let messages = scenario.messages();
    assert_eq!(messages.len(), 1);
    let code = link_code(&messages[0].text, &scenario.base);
    assert_eq!(
        messages[0].text,
        format!(
            "Abra se\u{75} documento: {}/d/{code} (dispon\u{ed}vel at\u{e9} 31/12)",
            scenario.base
        )
    );
    let conn = rusqlite::Connection::open(scenario.store.harness_path()).expect("opens to read");
    let (created_at, expires_at): (i64, i64) = conn
        .query_row(
            "SELECT created_at, expires_at FROM document_links WHERE org_id = ?1",
            rusqlite::params![scenario.org.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("reads the link");
    assert_eq!(expires_at - created_at, 3 * DAY_MS);
}
