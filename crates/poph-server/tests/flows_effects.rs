use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use poph_agent::Backoff;
use poph_evolution::{ATTACHMENT_CAP, ConfigEvolution, EvolutionClient};
use poph_flows::ProducedEffect;
use poph_flows::ir::Effect;
use poph_server::evolution::EvolutionChannel;
use poph_server::flow_effects::{
    FlowEffectOptions, FlowEffectReport, FlowEffects, RETRY_LIMIT_REASON, effect_of_transition,
};
use poph_server::flow_metrics::FlowMetrics;
use poph_server::http_effects::HttpEffectRegistry;
use poph_server::whatsapp_output::{WhatsAppOutput, WhatsAppOutputOptions};
use poph_store::ConversationStatus;
use poph_store::{
    Agente, ExecutionStart, ExecutionState, FlowEffect, NewAgent, NewConversation, NewDepartment,
    NewOrg, Store, StoredExecution, TransitionEffect,
};
use poph_types::config::{HttpEffectConfig, HttpEffectsConfig};
use poph_types::{
    DepartmentId, EffectState, EventActor, ExecutionStatus, FlowId, HarnessConfig, IntegrationId,
    OrgId, RecordEventKind, RecordId, RecordStatus, Registry as MetricsRegistry, RevisionId,
    Secret,
};
use serde_json::{Value, json};
use tracing_subscriber::fmt::MakeWriter;

const PHONE: &str = "5521999990001";
const TEAM_PHONE: &str = "5521988880002";
const CHAVE: &str = "chave-evo-fx21-teste";
const CAP: u64 = ATTACHMENT_CAP;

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

fn captured_logs() -> Arc<Mutex<Vec<u8>>> {
    static LOGS: OnceLock<Arc<Mutex<Vec<u8>>>> = OnceLock::new();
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

#[derive(Clone, Debug)]
struct Registro {
    path: String,
    apikey: Option<String>,
    body: Value,
}

#[derive(Clone)]
struct FakeEvolution {
    records: Arc<Mutex<Vec<Registro>>>,
    script: Arc<Mutex<Vec<(u16, Value)>>>,
    calls: Arc<AtomicUsize>,
}

async fn send_fake(
    State(evo): State<FakeEvolution>,
    Path(instancia): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let index = evo.calls.fetch_add(1, Ordering::SeqCst);
    let apikey = headers
        .get("apikey")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    evo.records.lock().unwrap().push(Registro {
        path: format!("instancia={instancia}"),
        apikey,
        body,
    });
    let script = evo.script.lock().unwrap();
    let (status, reply) = script
        .get(index)
        .or_else(|| script.last())
        .cloned()
        .unwrap_or((200, json!({"key": {"id": "MSG-FX21"}})));
    (
        StatusCode::from_u16(status).expect("script status"),
        Json(reply),
    )
}

async fn start_fake_evolution(
    script: Vec<(u16, Value)>,
) -> (String, FakeEvolution, tokio::task::JoinHandle<()>) {
    let evo = FakeEvolution {
        records: Arc::new(Mutex::new(Vec::new())),
        script: Arc::new(Mutex::new(script)),
        calls: Arc::new(AtomicUsize::new(0)),
    };
    let router = Router::new()
        .route("/message/sendText/{instance}", post(send_fake))
        .route("/message/sendMedia/{instance}", post(send_fake))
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
enum Instancia {
    Normal,
    NoKey,
    NoChannel,
}

struct Scenario {
    store: Arc<Store>,
    clock: Arc<AtomicI64>,
    org: OrgId,
    agente: Agente,
    integracao: Option<IntegrationId>,
    conversa: poph_types::ConversationId,
    ficha: RecordId,
    fluxo: FlowId,
    revision: RevisionId,
    evo: FakeEvolution,
    channels: Vec<EvolutionChannel>,
    metrics: Arc<FlowMetrics>,
    blobs: PathBuf,
    dir: PathBuf,
    evo_task: tokio::task::JoinHandle<()>,
}

impl Scenario {
    async fn fresh(label: &str, mode: Instancia, script: Vec<(u16, Value)>) -> Self {
        captured_logs();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("poph-fx21-{label}-{}-{stamp}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("dados")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = dir.join("dados");
        config.server.port = 7481;
        config.validate().expect("valid configuration");
        let blobs = config.blobs();

        let clock = Arc::new(AtomicI64::new(1_700_000_000_000));
        let ponteiro = Arc::clone(&clock);
        let store = Arc::new(
            Store::open(&config)
                .expect("opens the database")
                .with_clock(Arc::new(move || ponteiro.load(Ordering::SeqCst))),
        );

        let org = store
            .orgs()
            .create(NewOrg {
                name: "Loja FX-21".to_owned(),
                slug: "loja-fx21".to_owned(),
                config_json: String::new(),
            })
            .expect("creates the org")
            .id;
        let agente = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Atendente FX-21".to_owned(),
                    slug: "atendente-fx21".to_owned(),
                    ..Default::default()
                },
            )
            .expect("creates the agent");

        let integracao: Option<IntegrationId> = if mode == Instancia::NoChannel {
            None
        } else {
            Some(
                store
                    .create_integration(org, agente.id, "whatsapp".to_owned(), "active".to_owned())
                    .expect("creates the integration")
                    .id
                    .parse()
                    .expect("integration id"),
            )
        };

        let conversa = store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agente.id,
                    integration_id: integracao,
                    canal: "whatsapp".to_owned(),
                    peer_externo: Some(PHONE.to_owned()),
                    target_department: None,
                },
            )
            .expect("creates the conversation")
            .id;
        let ficha = store
            .cases()
            .by_conversation(org, conversa)
            .expect("reads the Case")
            .expect("the conversation is born with a Case")
            .id;

        let (fluxo, revision) = published_flow(&store, org);

        let (url, evo, evo_task) = start_fake_evolution(script).await;
        let customer = if mode == Instancia::NoKey {
            None
        } else {
            Some(
                EvolutionClient::new(
                    ConfigEvolution::new(url, "loja", Secret::new(CHAVE.to_owned()))
                        .expect("fake Evolution configuration"),
                )
                .expect("fake Evolution client"),
            )
        };
        let channels = match (mode, integracao) {
            (Instancia::NoChannel, _) | (_, None) => Vec::new(),
            (_, Some(integracao)) => vec![EvolutionChannel {
                org,
                instance: "loja".to_owned(),
                integration: integracao,
                secret: None,
                client: customer,
                attachment_limit: CAP,
            }],
        };

        let registry = MetricsRegistry::new();
        let metrics = Arc::new(FlowMetrics::register(&registry).expect("records the flow metrics"));

        Self {
            store,
            clock,
            org,
            agente,
            integracao,
            conversa,
            ficha,
            fluxo,
            revision,
            evo,
            channels,
            metrics,
            blobs,
            dir,
            evo_task,
        }
    }

    fn effects(&self) -> FlowEffects {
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
                missing_integration_delay: Duration::from_millis(10),
                ..FlowEffectOptions::default()
            },
        )
    }

    fn saida(&self) -> WhatsAppOutput {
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

    fn open(&self, effects: Vec<TransitionEffect>) -> StoredExecution {
        self.open_in_case(self.ficha, effects)
    }

    fn open_in_case(&self, ficha: RecordId, effects: Vec<TransitionEffect>) -> StoredExecution {
        self.store
            .flows()
            .release(self.org, self.agente.id, self.fluxo)
            .expect("grants the flow to the agent");
        self.store
            .executions()
            .start_execution(
                self.org,
                ExecutionStart {
                    chave_idempotencia: None,
                    case: ficha,
                    flow: self.fluxo,
                    revision: self.revision,
                    actor: EventActor::Agent,
                    ator_ref: Some("agente-de-teste"),
                    jev_decision: None,
                    initial_state: ExecutionState {
                        status: ExecutionStatus::Active,
                        no_atual: "boas_vindas".to_owned(),
                        dados_json: "{}".to_owned(),
                        acting_actors: Vec::new(),
                        result: None,
                        reason: None,
                    },
                    inbound_effects: effects,
                },
            )
            .expect("opens the execution")
    }

    fn other_case(&self, integracao: Option<IntegrationId>) -> RecordId {
        let canal = if integracao.is_some() {
            "whatsapp"
        } else {
            "console"
        };
        let conversa = self
            .store
            .conversations()
            .create(
                self.org,
                NewConversation {
                    agent_id: self.agente.id,
                    integration_id: integracao,
                    canal: canal.to_owned(),
                    peer_externo: Some("5521977770003".to_owned()),
                    target_department: None,
                },
            )
            .expect("cria a segunda conversa")
            .id;
        self.store
            .cases()
            .by_conversation(self.org, conversa)
            .expect("consulta")
            .expect("Ficha da segunda conversa")
            .id
    }

    fn case_effects(&self, execution: poph_types::ExecutionId) -> Vec<FlowEffect> {
        self.store
            .executions()
            .effects(self.org, execution)
            .expect("reads the effects")
    }

    fn events(&self, ficha: RecordId) -> Vec<poph_store::RecordEvent> {
        self.store
            .cases()
            .events(self.org, ficha, None, 100)
            .expect("reads the events")
    }

    fn conversa(&self) -> poph_store::Conversa {
        self.store
            .conversations()
            .get(self.org, self.conversa)
            .expect("reads the conversation")
    }

    fn outbox_items(&self) -> Vec<poph_store::OutboxItem> {
        self.store
            .outbox()
            .list_pending(self.org, 100)
            .expect("reads the outbox")
    }

    fn total_items(&self) -> i64 {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("opens to count");
        conn.query_row(
            "SELECT COUNT(*) FROM outbox WHERE org_id = ?1",
            rusqlite::params![self.org.to_string()],
            |line| line.get::<_, i64>(0),
        )
        .expect("conta a outbox")
    }

    fn records(&self) -> Vec<Registro> {
        self.evo.records.lock().unwrap().clone()
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        self.evo_task.abort();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn published_flow(store: &Store, org: OrgId) -> (FlowId, RevisionId) {
    let fluxo: FlowId = uuid::Uuid::now_v7().to_string().parse().expect("fluxo");
    let revision: RevisionId = uuid::Uuid::now_v7().to_string().parse().expect("revision");
    let conn = rusqlite::Connection::open(store.harness_path()).expect("opens to write");
    conn.execute(
        "INSERT INTO flows (id, org_id, slug, nome, descricao, status, draft_source,
                             current_revision, version)
         VALUES (?1, ?2, 'boas_vindas', 'Boas-vindas', '', 'active', '', 1, 1)",
        rusqlite::params![fluxo.to_string(), org.to_string()],
    )
    .expect("fluxo");
    conn.execute(
        "INSERT INTO flow_revisions (id, org_id, flow_id, number, fonte, source_sha256,
                                    definition_json, schema_versao, published_at, published_by,
                                    resolutions_json)
         VALUES (?1, ?2, ?3, 1, 'flow()', 'sha', '{}', 1, 1, 'admin_token', '{}')",
        rusqlite::params![revision.to_string(), org.to_string(), fluxo.to_string()],
    )
    .expect("revision");
    (fluxo, revision)
}

fn to_customer(texto: &str) -> TransitionEffect {
    effect_of_transition(&ProducedEffect {
        key: "etapa:boas_vindas/0".to_owned(),
        no: "etapa:boas_vindas".to_owned(),
        index: 0,
        effect: Effect::MessageToCustomer {
            text: texto.to_owned(),
        },
    })
}

fn notify(mensagem: &str) -> TransitionEffect {
    effect_of_transition(&ProducedEffect {
        key: "acao:boas_vindas.registrar/0".to_owned(),
        no: "acao:boas_vindas.registrar".to_owned(),
        index: 0,
        effect: Effect::NotifyWhatsApp {
            to: TEAM_PHONE.to_owned(),
            message: mensagem.to_owned(),
        },
    })
}

fn encaminhar(departamento: &str) -> TransitionEffect {
    effect_of_transition(&ProducedEffect {
        key: "acao:boas_vindas.transferir/0".to_owned(),
        no: "acao:boas_vindas.transferir".to_owned(),
        index: 0,
        effect: Effect::Forward {
            department: departamento.to_owned(),
        },
    })
}

fn departamento(scenario: &Scenario, nome: &str) -> DepartmentId {
    scenario
        .store
        .departments()
        .create(
            scenario.org,
            NewDepartment {
                name: nome.to_owned(),
                description: String::new(),
            },
        )
        .expect("creates the department")
        .id
}

#[tokio::test]
async fn customer_message_reaches_customer_once() {
    let scenario = Scenario::fresh("to-customer", Instancia::Normal, Vec::new()).await;
    let opened = scenario.open(vec![to_customer("We received your order!")]);
    let execution = opened.execution.id;
    assert_eq!(
        opened.effects.len(),
        1,
        "the effect entered the queue at the opening"
    );

    let effects = scenario.effects();
    let report = effects.cycle_for_org(scenario.org).await.expect("ciclo");
    assert_eq!(report.sent, 1, "um efeito entregue");

    let queue = scenario.case_effects(execution);
    assert_eq!(queue[0].state, EffectState::Sent);
    assert!(queue[0].enviado_em.is_some(), "carimbo de entrega");

    let items = scenario.outbox_items();
    assert_eq!(items.len(), 1, "um item na outbox");
    assert_eq!(items[0].conversation_id, scenario.conversa);
    assert_eq!(
        serde_json::from_str::<Value>(&items[0].content_json).expect("payload")["texto"],
        "We received your order!"
    );

    let saida = scenario.saida();
    let sent_items = saida.cycle().await.expect("outbox cycle");
    assert_eq!(sent_items.sent, 1);
    let records = scenario.records();
    assert_eq!(records.len(), 1, "one call to Evolution");
    assert_eq!(records[0].body["number"], PHONE);
    assert_eq!(records[0].body["text"], "We received your order!");
    assert_eq!(
        records[0].path, "instancia=loja",
        "through the org instance"
    );

    let report = effects
        .cycle_for_org(scenario.org)
        .await
        .expect("second cycle");
    assert_eq!(
        report.sent, 0,
        "a delivered effect does not go back to the queue"
    );
    assert_eq!(
        scenario.total_items(),
        1,
        "without a second item in the outbox"
    );

    assert_eq!(scenario.metrics.pending_effects.value(), 1);
    assert_eq!(scenario.metrics.sent_effects.value(), 1);
    assert_eq!(scenario.metrics.failed_effects.value(), 0);

    let sent_items: Vec<_> = scenario
        .events(scenario.ficha)
        .into_iter()
        .filter(|evento| evento.tipo == RecordEventKind::EffectSent)
        .collect();
    assert_eq!(sent_items.len(), 1, "um evento `efeito_enviado`");
}

#[tokio::test]
async fn notify_whatsapp_goes_to_team_not_customer() {
    let scenario = Scenario::fresh("notificar", Instancia::Normal, Vec::new()).await;
    let opened = scenario.open(vec![notify("Visit scheduled for tomorrow")]);
    let execution = opened.execution.id;

    let report = scenario
        .effects()
        .cycle_for_org(scenario.org)
        .await
        .expect("ciclo");
    assert_eq!(report.sent, 1);

    let records = scenario.records();
    assert_eq!(records.len(), 1);
    assert_eq!(
        records[0].body["number"], TEAM_PHONE,
        "goes to the team number"
    );
    assert_ne!(
        records[0].body["number"], PHONE,
        "it does not go to the customer"
    );
    assert_eq!(records[0].body["text"], "Visit scheduled for tomorrow");
    assert_eq!(records[0].apikey.as_deref(), Some(CHAVE));

    let queue = scenario.case_effects(execution);
    assert_eq!(queue[0].state, EffectState::Sent);
    assert!(
        scenario.outbox_items().is_empty(),
        "the notification does not use the conversation outbox"
    );
}

#[tokio::test]
async fn without_integration_effect_stays_pending_and_does_not_block_loop() {
    let scenario = Scenario::fresh("without-key", Instancia::NoKey, Vec::new()).await;
    let opened = scenario.open(vec![notify("notice to the team")]);
    let execution = opened.execution.id;

    let effects = scenario.effects();
    let report = effects.cycle_for_org(scenario.org).await.expect("ciclo");
    assert_eq!(report.deferred, 1, "it waits, it does not fail");
    assert_eq!(report.permanent_failures, 0);

    let queue = scenario.case_effects(execution);
    assert_eq!(queue[0].state, EffectState::Pending, "continua na fila");
    assert_eq!(queue[0].attempts, 0, "waiting does not consume an attempt");
    assert!(queue[0].ultimo_erro.is_none(), "waiting is not an error");
    assert!(queue[0].proxima_tentativa.is_some(), "the wait is marked");

    let report = effects.cycle_for_org(scenario.org).await.expect("ciclo");
    assert_eq!(report.deferred, 0, "a espera segura o efeito");
    assert_eq!(scenario.records().len(), 0, "no call to Evolution");

    let other = scenario.other_case(None);
    scenario.open_in_case(other, vec![to_customer("Message from another Case")]);
    scenario.advance(60);
    let report = effects.cycle_for_org(scenario.org).await.expect("ciclo");
    assert_eq!(report.sent, 1, "the other effect was delivered");
    assert_eq!(report.deferred, 1, "o da equipe continua esperando");
}

#[tokio::test]
async fn crash_between_enqueue_and_confirm_resends_and_accepts_duplicate() {
    let scenario = Scenario::fresh("queda", Instancia::Normal, Vec::new()).await;
    let opened = scenario.open(vec![to_customer("Bem-vindo!")]);
    let execution = opened.execution.id;
    let id = scenario.case_effects(execution)[0].id;

    scenario
        .store
        .effects()
        .start_send(scenario.org, id)
        .expect("pega o efeito");
    let (_, item) = scenario
        .store
        .outbox()
        .enqueue(
            scenario.org,
            poph_store::NewOutboxItem {
                conversation_id: scenario.conversa,
                turn_id: poph_types::TurnId::generate(),
                seq: 0,
                tipo: "text".to_owned(),
                content_json: json!({"texto": "Bem-vindo!"}).to_string(),
            },
        )
        .expect("enfileira a mensagem");
    assert!(!item.id.to_string().is_empty(), "o item da outbox existe");
    assert_eq!(
        scenario.case_effects(execution)[0].state,
        EffectState::Sending,
        "the attempt mark was recorded"
    );

    let report = scenario
        .effects()
        .cycle_for_org(scenario.org)
        .await
        .expect("ciclo");
    assert_eq!(report.sent, 1, "o reenvio acontece");
    assert_eq!(scenario.case_effects(execution)[0].state, EffectState::Sent);

    let items = scenario.outbox_items();
    assert_eq!(items.len(), 2, "the rare duplicate is accepted, not hidden");
    scenario.saida().cycle().await.expect("outbox cycle");
    assert_eq!(scenario.records().len(), 2, "both reach the customer");
}

#[tokio::test]
async fn permanent_failure_becomes_failed_with_event_and_metric() {
    let scenario = Scenario::fresh(
        "definitiva",
        Instancia::Normal,
        vec![(400, json!({"message": "invalid number"}))],
    )
    .await;
    let opened = scenario.open(vec![notify("aviso")]);
    let execution = opened.execution.id;

    let report = scenario
        .effects()
        .cycle_for_org(scenario.org)
        .await
        .expect("ciclo");
    assert_eq!(report.permanent_failures, 1, "4xx is not retried");

    let queue = scenario.case_effects(execution);
    assert_eq!(queue[0].state, EffectState::Failed);
    assert!(queue[0].ultimo_erro.is_some(), "o motivo fica gravado");
    assert_eq!(queue[0].attempts, 1);
    assert_eq!(scenario.metrics.failed_effects.value(), 1);

    let current = scenario
        .store
        .executions()
        .get(scenario.org, execution)
        .expect("reads the execution");
    assert_eq!(current.status, ExecutionStatus::Active);
    assert_eq!(scenario.conversa().status, ConversationStatus::Open);

    let failures: Vec<_> = scenario
        .events(scenario.ficha)
        .into_iter()
        .filter(|evento| evento.tipo == RecordEventKind::EffectFailed)
        .collect();
    assert_eq!(failures.len(), 1, "um evento `efeito_falhou`");

    let report = scenario
        .effects()
        .cycle_for_org(scenario.org)
        .await
        .expect("ciclo");
    assert_eq!(report, FlowEffectReport::default(), "nothing more to do");
}

#[tokio::test]
async fn transient_failure_retries_and_passes() {
    let scenario = Scenario::fresh(
        "transitoria",
        Instancia::Normal,
        vec![
            (503, json!({"message": "unavailable"})),
            (200, json!({"key": {"id": "MSG-FX21-2"}})),
        ],
    )
    .await;
    let opened = scenario.open(vec![notify("aviso")]);
    let execution = opened.execution.id;

    let effects = scenario.effects();
    let report = effects.cycle_for_org(scenario.org).await.expect("ciclo");
    assert_eq!(report.transient_failures, 1);
    let queue = scenario.case_effects(execution);
    assert_eq!(
        queue[0].state,
        EffectState::Pending,
        "goes back to the queue"
    );
    assert_eq!(queue[0].attempts, 1);
    assert!(queue[0].proxima_tentativa.is_some(), "espera marcada");

    let report = effects.cycle_for_org(scenario.org).await.expect("ciclo");
    assert_eq!(report, FlowEffectReport::default());
    assert_eq!(scenario.records().len(), 1, "one attempt so far");

    scenario.advance(50);
    let report = effects.cycle_for_org(scenario.org).await.expect("ciclo");
    assert_eq!(report.sent, 1);
    assert_eq!(scenario.records().len(), 2);
    let queue = scenario.case_effects(execution);
    assert_eq!(queue[0].state, EffectState::Sent);
    assert_eq!(queue[0].attempts, 2, "duas tentativas contadas");
}

#[tokio::test]
async fn forward_transfers_conversation_and_keeps_case_open() {
    let scenario = Scenario::fresh("encaminhar", Instancia::Normal, Vec::new()).await;
    let sales = departamento(&scenario, "Comercial");
    let opened = scenario.open(vec![encaminhar("Comercial")]);
    let execution = opened.execution.id;

    let report = scenario
        .effects()
        .cycle_for_org(scenario.org)
        .await
        .expect("ciclo");
    assert_eq!(report.sent, 1);

    let conversa = scenario.conversa();
    assert_eq!(conversa.status, ConversationStatus::Transferred);
    assert_eq!(conversa.target_department, Some(sales));

    let ficha = scenario
        .store
        .cases()
        .get(scenario.org, scenario.ficha)
        .expect("reads the Case");
    assert_eq!(ficha.status, RecordStatus::Open);

    let audit = scenario
        .store
        .audit()
        .list(
            scenario.org,
            poph_store::Page {
                after: None,
                limit: 50,
            },
        )
        .expect("reads the audit");
    let transfer = audit
        .iter()
        .find(|registration| registration.acao == "transfer")
        .expect("transfer audit");
    assert_eq!(transfer.ator_tipo, "system");

    let types: Vec<RecordEventKind> = scenario
        .events(scenario.ficha)
        .into_iter()
        .map(|evento| evento.tipo)
        .collect();
    assert!(types.contains(&RecordEventKind::EffectSent));
    assert!(types.contains(&RecordEventKind::ServiceTransferred));

    assert_eq!(scenario.case_effects(execution)[0].state, EffectState::Sent);
}

#[tokio::test]
async fn missing_department_becomes_failed_without_reverting_transition() {
    let scenario = Scenario::fresh("without-department", Instancia::Normal, Vec::new()).await;
    departamento(&scenario, "Comercial");
    departamento(&scenario, "Support");
    let opened = scenario.open(vec![encaminhar("Financeiro")]);
    let execution = opened.execution.id;

    let report = scenario
        .effects()
        .cycle_for_org(scenario.org)
        .await
        .expect("ciclo");
    assert_eq!(report.permanent_failures, 1);

    let queue = scenario.case_effects(execution);
    assert_eq!(queue[0].state, EffectState::Failed);
    let motivo = queue[0].ultimo_erro.clone().unwrap_or_default();
    assert!(
        motivo.contains("Financeiro"),
        "the reason says which department was missing: {motivo}"
    );

    assert_eq!(scenario.conversa().status, ConversationStatus::Open);
    let current = scenario
        .store
        .executions()
        .get(scenario.org, execution)
        .expect("reads the execution");
    assert_eq!(current.status, ExecutionStatus::Active);
}

#[tokio::test]
async fn whatsapp_4000_character_limit_is_respected() {
    let scenario = Scenario::fresh("limite", Instancia::Normal, Vec::new()).await;
    let long = "a".repeat(5_000);
    scenario.open(vec![notify(&long)]);

    let report = scenario
        .effects()
        .cycle_for_org(scenario.org)
        .await
        .expect("ciclo");
    assert_eq!(report.sent, 1);

    let records = scenario.records();
    let sent = records[0].body["text"]
        .as_str()
        .expect("texto enviado")
        .to_owned();
    assert_eq!(sent.chars().count(), 4_000, "corta no teto do canal");
    assert!(sent.ends_with('…'), "and it warns that it cut: {sent:.10}");
}

#[tokio::test]
async fn phone_does_not_appear_in_log_or_stored_reason() {
    let logs = captured_logs();
    let scenario = Scenario::fresh(
        "telefone",
        Instancia::Normal,
        vec![
            (200, json!({"key": {"id": "MSG-FX21-3"}})),
            (400, json!({"message": "destino recusado"})),
        ],
    )
    .await;
    scenario.open(vec![notify("aviso 1")]);
    let other = scenario.other_case(scenario.integracao);
    let failure = scenario.open_in_case(other, vec![notify("aviso 2")]);
    let effects = scenario.effects();
    let report = effects.cycle_for_org(scenario.org).await.expect("ciclo");
    assert_eq!(report.sent, 1);
    assert_eq!(report.permanent_failures, 1);

    let motivo = scenario.case_effects(failure.execution.id)[0]
        .ultimo_erro
        .clone()
        .unwrap_or_default();
    assert!(!motivo.is_empty(), "a falha tem motivo");
    assert!(
        !motivo.contains(TEAM_PHONE),
        "reason without the phone: {motivo}"
    );
    assert!(!motivo.contains(CHAVE), "reason without the key: {motivo}");

    let texto = String::from_utf8_lossy(&logs.lock().unwrap()).to_string();
    assert!(!texto.is_empty(), "o coletor de log funcionou");
    assert!(
        !texto.contains(PHONE),
        "the customer phone may not appear in the log"
    );
    assert!(
        !texto.contains(TEAM_PHONE),
        "the team phone may not appear in the log"
    );
    assert!(
        !texto.contains(CHAVE),
        "the Evolution key may not appear in the log"
    );
}

#[tokio::test]
async fn customer_message_waits_for_conversation_turn() {
    let scenario = Scenario::fresh("espera-turno", Instancia::Normal, Vec::new()).await;
    let opened = scenario.open(vec![to_customer("Mensagem fixa da etapa")]);
    let execution = opened.execution.id;

    let turno = scenario
        .store
        .turns()
        .start(scenario.org, scenario.conversa, Some(scenario.agente.id))
        .expect("opens the turn");

    let effects = scenario.effects();
    let report = effects.cycle_for_org(scenario.org).await.expect("ciclo");
    assert_eq!(report.deferred, 1);
    assert!(
        scenario.outbox_items().is_empty(),
        "nothing in the outbox yet"
    );
    let queue = scenario.case_effects(execution);
    assert_eq!(queue[0].state, EffectState::Pending);
    assert_eq!(
        queue[0].attempts, 0,
        "waiting for the turn does not consume an attempt"
    );

    scenario
        .store
        .turns()
        .finalise(
            scenario.org,
            turno.id,
            poph_store::TurnFinalization {
                state: Some(poph_store::TurnState::Completed),
                ..Default::default()
            },
        )
        .expect("fecha o turno");
    scenario.advance(50);
    let report = effects.cycle_for_org(scenario.org).await.expect("ciclo");
    assert_eq!(report.sent, 1);
    assert_eq!(scenario.outbox_items().len(), 1);
}

#[tokio::test]
async fn customer_message_with_closed_conversation_becomes_failed() {
    let scenario = Scenario::fresh("encerrada", Instancia::Normal, Vec::new()).await;
    let opened = scenario.open(vec![to_customer("Mensagem fixa")]);
    let execution = opened.execution.id;

    scenario
        .store
        .conversations()
        .close_audited(
            scenario.org,
            scenario.conversa,
            scenario.conversa().version,
            "atendente-de-teste".to_owned(),
        )
        .expect("closes the conversation");

    let report = scenario
        .effects()
        .cycle_for_org(scenario.org)
        .await
        .expect("ciclo");
    assert_eq!(report.permanent_failures, 1);

    let queue = scenario.case_effects(execution);
    assert_eq!(queue[0].state, EffectState::Failed);
    assert!(
        queue[0]
            .ultimo_erro
            .as_deref()
            .unwrap_or_default()
            .contains("encerrada"),
        "the reason says the conversation is closed: {:?}",
        queue[0].ultimo_erro
    );
    assert_eq!(
        scenario.total_items(),
        0,
        "nothing enters the outbox of a closed conversation"
    );
}

#[tokio::test]
async fn exhausted_attempts_become_failed_with_correct_reason() {
    let scenario = Scenario::fresh(
        "esgotado",
        Instancia::Normal,
        vec![(503, json!({"message": "unavailable"}))],
    )
    .await;
    let opened = scenario.open(vec![notify("aviso")]);
    let execution = opened.execution.id;
    let effects = FlowEffects::new(
        Arc::clone(&scenario.store),
        &scenario.channels,
        scenario.blobs.clone(),
        Some(Arc::clone(&scenario.metrics)),
        FlowEffectOptions {
            max_attempts: 2,
            backoff: Backoff {
                base: Duration::from_millis(1),
                factor: 2,
                cap: Duration::from_millis(5),
            },
            missing_integration_delay: Duration::from_millis(10),
            ..FlowEffectOptions::default()
        },
    );

    effects.cycle_for_org(scenario.org).await.expect("1ª");
    scenario.advance(50);
    effects.cycle_for_org(scenario.org).await.expect("2ª");
    scenario.advance(50);
    let report = effects.cycle_for_org(scenario.org).await.expect("3ª");
    assert_eq!(report.exhausted, 1);

    let queue = scenario.case_effects(execution);
    assert_eq!(queue[0].state, EffectState::Failed);
    assert_eq!(queue[0].attempts, 2, "o teto de tentativas vale");
    assert_eq!(queue[0].ultimo_erro.as_deref(), Some(RETRY_LIMIT_REASON));
    assert_eq!(scenario.metrics.failed_effects.value(), 1);
}

const CALENDAR_AUTH: &str = "Bearer segredo-agenda-fx-teste";
const CALENDAR_VAR: &str = "POPH_HTTP_EFFECT_CALENDAR_AUTHORIZATION";
const CALENDAR_PATH: &str = "/internal/v1/cases/calendar-effects";
const START: &str = "2027-01-10T14:00:00-03:00";
const END: &str = "2027-01-10T15:00:00-03:00";

#[derive(Clone, Debug)]
struct Call {
    authorization: Option<String>,
    idempotency: Option<String>,
    content_type: Option<String>,
    body: Value,
}

#[derive(Clone)]
struct FakeCalendar {
    calls: Arc<Mutex<Vec<Call>>>,
    script: Arc<Mutex<Vec<(u16, Value)>>>,
    delay: Duration,
}

async fn receive_calendar(
    State(receiver): State<FakeCalendar>,
    headers: HeaderMap,
    body: Bytes,
) -> (StatusCode, Json<Value>) {
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    };
    let index = {
        let mut calls = receiver.calls.lock().unwrap();
        calls.push(Call {
            authorization: header("authorization"),
            idempotency: header("idempotency-key"),
            content_type: header("content-type"),
            body: serde_json::from_slice(&body).unwrap_or(Value::Null),
        });
        calls.len() - 1
    };
    if !receiver.delay.is_zero() {
        tokio::time::sleep(receiver.delay).await;
    }
    let script = receiver.script.lock().unwrap();
    let (status, reply) = script
        .get(index)
        .or_else(|| script.last())
        .cloned()
        .unwrap_or((200, json!({})));
    (
        StatusCode::from_u16(status).expect("script status"),
        Json(reply),
    )
}

async fn start_fake_calendar(
    script: Vec<(u16, Value)>,
    delay: Duration,
) -> (String, FakeCalendar, tokio::task::JoinHandle<()>) {
    let receiver = FakeCalendar {
        calls: Arc::new(Mutex::new(Vec::new())),
        script: Arc::new(Mutex::new(script)),
        delay,
    };
    let router = Router::new()
        .route(CALENDAR_PATH, post(receive_calendar))
        .with_state(receiver.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port of the fake schedule");
    let address = listener.local_addr().expect("address of the fake schedule");
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{address}"), receiver, task)
}

fn calendar_registry(
    org: OrgId,
    base: &str,
    timeout_ms: u64,
    secret: Option<&str>,
) -> Arc<HttpEffectRegistry> {
    let mut kinds = BTreeMap::new();
    kinds.insert(
        "sincronizar_agenda".to_owned(),
        HttpEffectConfig {
            url: format!("{base}{CALENDAR_PATH}"),
            authorization_env: CALENDAR_VAR.to_owned(),
            timeout_ms,
        },
    );
    let mut config: HttpEffectsConfig = BTreeMap::new();
    config.insert(org, kinds);
    let secret = secret.map(str::to_owned);
    Arc::new(
        HttpEffectRegistry::from_config(&config, |name| {
            if name == CALENDAR_VAR {
                secret.clone().map(Secret::new)
            } else {
                None
            }
        })
        .expect("registro da agenda"),
    )
}

fn calendar(
    operation: &str,
    start: Option<&str>,
    end: Option<&str>,
    title: Option<&str>,
    location: Option<&str>,
    executor: Option<&str>,
) -> TransitionEffect {
    effect_of_transition(&ProducedEffect {
        key: "acao:boas_vindas.agendar/0".to_owned(),
        no: "acao:boas_vindas.agendar".to_owned(),
        index: 0,
        effect: Effect::SyncCalendar {
            operation: operation.to_owned(),
            start: start.map(str::to_owned),
            end: end.map(str::to_owned),
            title: title.map(str::to_owned),
            location: location.map(str::to_owned),
            executor: executor.map(str::to_owned),
        },
    })
}

fn calendar_calls(receiver: &FakeCalendar) -> Vec<Call> {
    receiver.calls.lock().unwrap().clone()
}

#[tokio::test]
async fn calendar_create_sends_literal_context_body_and_headers() {
    let (base, receiver, task) =
        start_fake_calendar(vec![(200, json!({"status": "ok"}))], Duration::ZERO).await;
    let scenario = Scenario::fresh("agenda-create", Instancia::NoChannel, Vec::new()).await;
    let opened = scenario.open(vec![calendar(
        "create",
        Some(START),
        Some(END),
        Some("Visita"),
        Some("Rua A, 10"),
        Some("exec_123"),
    )]);
    let execution = opened.execution.id;
    let effect = scenario.case_effects(execution).remove(0);

    let report = scenario
        .effects()
        .with_http_effects(calendar_registry(
            scenario.org,
            &base,
            5_000,
            Some(CALENDAR_AUTH),
        ))
        .cycle_for_org(scenario.org)
        .await
        .expect("ciclo");
    assert_eq!(report.sent, 1);

    let calls = calendar_calls(&receiver);
    assert_eq!(calls.len(), 1);
    let call = &calls[0];
    assert_eq!(call.authorization.as_deref(), Some(CALENDAR_AUTH));
    assert_eq!(
        call.idempotency.as_deref(),
        Some(effect.id.to_string().as_str())
    );
    assert_eq!(call.content_type.as_deref(), Some("application/json"));
    assert_eq!(
        call.body,
        json!({
            "context": {
                "org_id": scenario.org.to_string(),
                "case_id": scenario.ficha.to_string(),
                "execution_id": execution.to_string(),
                "effect_id": effect.id.to_string(),
                "effect_key": "acao:boas_vindas.agendar/0",
                "flow_id": scenario.fluxo.to_string(),
            },
            "operation": "create",
            "event": {
                "start": START,
                "end": END,
                "title": "Visita",
                "location": "Rua A, 10",
                "executor_id": "exec_123",
            },
        })
    );
    assert_eq!(scenario.case_effects(execution)[0].state, EffectState::Sent);
    task.abort();
}

#[tokio::test]
async fn calendar_minimal_create_and_remove_omit_absent_members() {
    let (base, receiver, task) = start_fake_calendar(vec![(200, json!({}))], Duration::ZERO).await;
    let scenario = Scenario::fresh("agenda-minima", Instancia::NoChannel, Vec::new()).await;
    scenario.open(vec![calendar(
        "create",
        Some(START),
        None,
        None,
        None,
        None,
    )]);
    let other = scenario.other_case(None);
    scenario.open_in_case(
        other,
        vec![calendar("remove", None, None, None, None, None)],
    );

    let report = scenario
        .effects()
        .with_http_effects(calendar_registry(
            scenario.org,
            &base,
            5_000,
            Some(CALENDAR_AUTH),
        ))
        .cycle_for_org(scenario.org)
        .await
        .expect("ciclo");
    assert_eq!(report.sent, 2);

    let calls = calendar_calls(&receiver);
    let create = calls
        .iter()
        .find(|call| call.body["operation"] == "create")
        .expect("creation call");
    assert_eq!(create.body["event"], json!({"start": START}));
    let remove = calls
        .iter()
        .find(|call| call.body["operation"] == "remove")
        .expect("removal call");
    assert!(
        remove.body.get("event").is_none(),
        "remove carries no event"
    );
    assert_eq!(remove.body["context"]["case_id"], json!(other.to_string()));
    task.abort();
}

#[tokio::test]
async fn calendar_without_configuration_waits_without_request() {
    let (_base, receiver, task) = start_fake_calendar(Vec::new(), Duration::ZERO).await;
    let scenario =
        Scenario::fresh("schedule-without-config", Instancia::NoChannel, Vec::new()).await;
    let opened = scenario.open(vec![calendar(
        "create",
        Some(START),
        None,
        Some("Visita"),
        None,
        None,
    )]);
    let execution = opened.execution.id;

    let report = scenario
        .effects()
        .cycle_for_org(scenario.org)
        .await
        .expect("ciclo");
    assert_eq!(
        report.deferred, 1,
        "without configuration the wait is the outcome"
    );
    assert_eq!(report.permanent_failures, 0);
    let queue = scenario.case_effects(execution);
    assert_eq!(queue[0].state, EffectState::Pending);
    assert_eq!(queue[0].attempts, 0);
    assert!(calendar_calls(&receiver).is_empty());
    task.abort();
}

#[tokio::test]
async fn calendar_without_credential_in_environment_waits() {
    let (base, receiver, task) = start_fake_calendar(Vec::new(), Duration::ZERO).await;
    let scenario = Scenario::fresh(
        "schedule-without-credential",
        Instancia::NoChannel,
        Vec::new(),
    )
    .await;
    let opened = scenario.open(vec![calendar(
        "create",
        Some(START),
        None,
        Some("Visita"),
        None,
        None,
    )]);
    let execution = opened.execution.id;

    let report = scenario
        .effects()
        .with_http_effects(calendar_registry(scenario.org, &base, 5_000, None))
        .cycle_for_org(scenario.org)
        .await
        .expect("ciclo");
    assert_eq!(report.deferred, 1);
    let queue = scenario.case_effects(execution);
    assert_eq!(queue[0].state, EffectState::Pending);
    assert_eq!(queue[0].attempts, 0);
    assert!(calendar_calls(&receiver).is_empty());
    task.abort();
}

#[tokio::test]
async fn calendar_transient_status_retries_with_the_same_key() {
    let (base, receiver, task) = start_fake_calendar(
        vec![
            (
                503,
                json!({"error": {"code": "INTERNAL", "message": "unavailable"}}),
            ),
            (200, json!({})),
        ],
        Duration::ZERO,
    )
    .await;
    let scenario = Scenario::fresh("agenda-transitoria", Instancia::NoChannel, Vec::new()).await;
    let opened = scenario.open(vec![calendar(
        "create",
        Some(START),
        None,
        Some("Visita"),
        None,
        None,
    )]);
    let execution = opened.execution.id;
    let effects = scenario.effects().with_http_effects(calendar_registry(
        scenario.org,
        &base,
        5_000,
        Some(CALENDAR_AUTH),
    ));

    let report = effects.cycle_for_org(scenario.org).await.expect("1º ciclo");
    assert_eq!(report.transient_failures, 1);
    let queue = scenario.case_effects(execution);
    assert_eq!(
        queue[0].state,
        EffectState::Pending,
        "goes back to the queue"
    );
    assert_eq!(queue[0].attempts, 1);
    let reason = queue[0].ultimo_erro.clone().unwrap_or_default();
    assert!(
        reason.contains("HTTP 503") && reason.contains("INTERNAL"),
        "reason: {reason}"
    );

    scenario.advance(50);
    let report = effects
        .cycle_for_org(scenario.org)
        .await
        .expect("2nd cycle");
    assert_eq!(report.sent, 1);
    let calls = calendar_calls(&receiver);
    assert_eq!(calls.len(), 2, "a new attempt");
    assert!(calls[0].idempotency.is_some());
    assert_eq!(calls[0].idempotency, calls[1].idempotency, "mesma chave");
    assert_eq!(scenario.case_effects(execution)[0].state, EffectState::Sent);
    task.abort();
}

#[tokio::test]
async fn calendar_permanent_4xx_fails_once_and_keeps_only_the_code() {
    let (base, receiver, task) = start_fake_calendar(
        vec![(
            422,
            json!({"error": {
                "code": "EXECUTOR_NOT_FOUND",
                "message": "executor sumiu da agenda do cliente",
                "details": {},
                "request_id": "req-agenda-1",
            }}),
        )],
        Duration::ZERO,
    )
    .await;
    let scenario = Scenario::fresh("agenda-permanente", Instancia::NoChannel, Vec::new()).await;
    let opened = scenario.open(vec![calendar(
        "create",
        Some(START),
        None,
        Some("Visita"),
        None,
        Some("exec_999"),
    )]);
    let execution = opened.execution.id;
    let effects = scenario.effects().with_http_effects(calendar_registry(
        scenario.org,
        &base,
        5_000,
        Some(CALENDAR_AUTH),
    ));

    let report = effects.cycle_for_org(scenario.org).await.expect("ciclo");
    assert_eq!(report.permanent_failures, 1, "4xx is not retried");
    let queue = scenario.case_effects(execution);
    assert_eq!(queue[0].state, EffectState::Failed);
    let reason = queue[0].ultimo_erro.clone().unwrap_or_default();
    assert!(reason.contains("EXECUTOR_NOT_FOUND"), "reason: {reason}");
    assert!(!reason.contains("sumiu"), "the raw body is not written");
    assert_eq!(scenario.metrics.failed_effects.value(), 1);
    assert_eq!(calendar_calls(&receiver).len(), 1);

    scenario.advance(50);
    let report = effects
        .cycle_for_org(scenario.org)
        .await
        .expect("2nd cycle");
    assert_eq!(report, FlowEffectReport::default(), "it does not try again");
    assert_eq!(calendar_calls(&receiver).len(), 1);
    task.abort();
}

#[tokio::test]
async fn calendar_timeout_is_transient() {
    let (base, _receiver, task) =
        start_fake_calendar(vec![(200, json!({}))], Duration::from_millis(400)).await;
    let scenario = Scenario::fresh("agenda-tempo", Instancia::NoChannel, Vec::new()).await;
    let opened = scenario.open(vec![calendar(
        "create",
        Some(START),
        None,
        Some("Visita"),
        None,
        None,
    )]);
    let execution = opened.execution.id;

    let report = scenario
        .effects()
        .with_http_effects(calendar_registry(
            scenario.org,
            &base,
            50,
            Some(CALENDAR_AUTH),
        ))
        .cycle_for_org(scenario.org)
        .await
        .expect("ciclo");
    assert_eq!(report.transient_failures, 1, "estouro de tempo repete");
    let queue = scenario.case_effects(execution);
    assert_eq!(queue[0].state, EffectState::Pending);
    assert!(
        queue[0]
            .ultimo_erro
            .as_deref()
            .is_some_and(|reason| reason.contains("timed out")),
        "motivo: {:?}",
        queue[0].ultimo_erro
    );
    task.abort();
}

#[tokio::test]
async fn calendar_secret_stays_out_of_logs_and_stored_reason() {
    let (base, _receiver, task) = start_fake_calendar(
        vec![(
            401,
            json!({"error": {
                "code": "UNAUTHORIZED",
                "message": format!("credencial recebida: {CALENDAR_AUTH}"),
            }}),
        )],
        Duration::ZERO,
    )
    .await;
    let scenario = Scenario::fresh("agenda-segredo", Instancia::NoChannel, Vec::new()).await;
    let opened = scenario.open(vec![calendar(
        "create",
        Some(START),
        None,
        Some("Visita"),
        None,
        None,
    )]);
    let execution = opened.execution.id;

    let report = scenario
        .effects()
        .with_http_effects(calendar_registry(
            scenario.org,
            &base,
            5_000,
            Some(CALENDAR_AUTH),
        ))
        .cycle_for_org(scenario.org)
        .await
        .expect("ciclo");
    assert_eq!(report.permanent_failures, 1);
    let token = "segredo-agenda-fx-teste";
    let logs = String::from_utf8_lossy(&captured_logs().lock().unwrap()).to_string();
    assert!(
        !logs.contains(token),
        "the credential may not go to the log"
    );
    let queue = scenario.case_effects(execution);
    let reason = queue[0].ultimo_erro.clone().unwrap_or_default();
    assert!(reason.contains("UNAUTHORIZED"));
    assert!(!reason.contains(token), "not even in the recorded reason");
    let events = format!("{:?}", scenario.events(scenario.ficha));
    assert!(!events.contains(token), "not even in the Case events");
    task.abort();
}

#[tokio::test]
async fn calendar_body_over_16_kib_fails_without_request() {
    let (base, receiver, task) = start_fake_calendar(vec![(200, json!({}))], Duration::ZERO).await;
    let scenario = Scenario::fresh("agenda-grande", Instancia::NoChannel, Vec::new()).await;
    let title = "a".repeat(17 * 1024);
    let opened = scenario.open(vec![calendar(
        "create",
        Some(START),
        None,
        Some(&title),
        None,
        None,
    )]);
    let execution = opened.execution.id;

    let report = scenario
        .effects()
        .with_http_effects(calendar_registry(
            scenario.org,
            &base,
            5_000,
            Some(CALENDAR_AUTH),
        ))
        .cycle_for_org(scenario.org)
        .await
        .expect("ciclo");
    assert_eq!(report.permanent_failures, 1);
    let queue = scenario.case_effects(execution);
    assert_eq!(queue[0].state, EffectState::Failed);
    assert!(
        queue[0]
            .ultimo_erro
            .as_deref()
            .is_some_and(|reason| reason.contains("16 KiB")),
        "motivo: {:?}",
        queue[0].ultimo_erro
    );
    assert!(
        calendar_calls(&receiver).is_empty(),
        "nothing leaves the machine"
    );
    task.abort();
}

#[tokio::test]
async fn calendar_and_whatsapp_effects_share_one_cycle() {
    let (base, receiver, task) = start_fake_calendar(vec![(200, json!({}))], Duration::ZERO).await;
    let scenario = Scenario::fresh("agenda-mista", Instancia::Normal, Vec::new()).await;
    let opened = scenario.open(vec![
        notify("aviso"),
        calendar("create", Some(START), None, Some("Visita"), None, None),
    ]);
    let execution = opened.execution.id;

    let report = scenario
        .effects()
        .with_http_effects(calendar_registry(
            scenario.org,
            &base,
            5_000,
            Some(CALENDAR_AUTH),
        ))
        .cycle_for_org(scenario.org)
        .await
        .expect("ciclo");
    assert_eq!(report.sent, 2, "WhatsApp and schedule in the same cycle");
    assert_eq!(scenario.records().len(), 1, "one sending to WhatsApp");
    assert_eq!(
        calendar_calls(&receiver).len(),
        1,
        "one sending to the schedule"
    );
    assert!(
        scenario
            .case_effects(execution)
            .iter()
            .all(|effect| effect.state == EffectState::Sent)
    );
    task.abort();
}
