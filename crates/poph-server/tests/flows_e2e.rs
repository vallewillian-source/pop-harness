use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsG9, MetricsMemory, MetricsTurn};
use poph_agent::turn::{
    FuturePause, NoopObserver, Pause, TurnEngine, TurnInput, TurnOptions, TurnSummary,
};
use poph_core::llm::{FakeProvider, FinishReason, LlmEvent, Script, ToolCall, Usage};
use poph_flows::{Limits, compile};
use poph_jev::{FakeJev, JevEngine};
use poph_store::{
    ConversationStatus, Direction, NewAgent, NewConversation, NewFlow, NewMessage, NewOrg,
    RevisionPublication, Role, Store, TurnState,
};
use poph_types::{AgentId, ConversationId, FlowsConfig, JevGates, MessageId, OrgId, RecordStatus};
use serde_json::{Value, json};

struct NoWait;

impl Pause for NoWait {
    fn wait(&self, _duration: Duration) -> FuturePause {
        Box::pin(async {})
    }
}

const ALL: [&str; 3] = [
    poph_agent::turn::NAME_RUN_ACTION,
    poph_agent::turn::NAME_ABANDON,
    poph_agent::turn::NAME_TOOL_START,
];

struct Scenario {
    dir: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    agent: AgentId,
}

impl Scenario {
    fn fresh(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "poph-fx24-{label}-{}-{}",
            std::process::id(),
            AgentId::generate()
        ));
        std::fs::create_dir_all(&dir).expect("test folder");
        let store = Arc::new(
            Store::open_at(&dir.join("harness.db"), &dir.join("rag.db"))
                .expect("opens the database"),
        );
        let org = store
            .orgs()
            .create(NewOrg {
                name: format!("Org {label}"),
                slug: format!("org-{label}-{}", AgentId::generate()),
                config_json: "{}".to_owned(),
            })
            .expect("creates the org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: format!("Bia {label}"),
                    slug: format!("bia-{label}"),
                    grouping_window_ms: 0,
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
            .id;
        let scenario = Self {
            dir,
            store,
            org,
            agent,
        };
        scenario.habilitar(&ALL);
        scenario
    }

    fn habilitar(&self, tools: &[&str]) {
        let structured = json!({
            "tools": tools
                .iter()
                .map(|name| json!({ "name": name, "enabled": true }))
                .collect::<Vec<_>>()
        })
        .to_string();
        let current = self.store.instructions().version(self.org, self.agent);
        let expected_value = match current {
            Ok(Some(version)) => version,
            _ => 0,
        };
        self.store
            .instructions()
            .save(
                self.org,
                self.agent,
                expected_value,
                &structured,
                "# Bia\n\nYou are the attendant at FixProLar.",
                true,
            )
            .expect("writes the instructions");
    }

    fn create_flow(
        &self,
        slug: &str,
        name: &str,
        script: &str,
        release: bool,
    ) -> poph_types::FlowId {
        let flow = self
            .store
            .flows()
            .create(
                self.org,
                NewFlow {
                    slug: slug.to_owned(),
                    name: name.to_owned(),
                    description: String::new(),
                    draft_source: script.to_owned(),
                },
            )
            .expect("creates the flow");
        let compiled = compile(script, &Limits::default());
        let ir = compiled.ir().expect("o script do teste compila");
        self.store
            .revisions()
            .publish_revision(
                self.org,
                flow.id,
                RevisionPublication {
                    expected: flow.version,
                    source: script.to_owned(),
                    definition_json: serde_json::to_string(ir).expect("IR em JSON"),
                    schema_version: Some(ir.schema_version),
                    resolutions_json: "{}".to_owned(),
                    actor_kind: "system".to_owned(),
                    actor_id: None,
                },
            )
            .expect("publishes the revision");
        if release {
            self.store
                .flows()
                .release(self.org, self.agent, flow.id)
                .expect("grants the flow");
        }
        flow.id
    }

    fn conversation(&self) -> ConversationId {
        self.store
            .conversations()
            .create(
                self.org,
                NewConversation {
                    agent_id: self.agent,
                    integration_id: None,
                    channel: "cli".to_owned(),
                    external_peer: Some("cliente-ficticio".to_owned()),
                    target_department: None,
                },
            )
            .expect("opens the conversation")
            .id
    }

    fn speak(&self, conversation: ConversationId, text: &str) -> MessageId {
        self.store
            .messages()
            .write(
                self.org,
                NewMessage {
                    conversation_id: conversation,
                    direction: Direction::Inbound,
                    role: Role::User,
                    text: text.to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                    origin: poph_store::Origin::Agent,
                    author_name: None,
                },
            )
            .expect("writes the message")
            .id
    }

    fn engine(
        &self,
        scripts: Vec<Script>,
        jev: Option<Arc<JevEngine>>,
        flows: Option<FlowsConfig>,
    ) -> (TurnEngine, Arc<FakeProvider>) {
        let config = ConfigHot::new(
            Arc::clone(&self.store),
            HotConfigOptions::default(),
            MetricsMemory::own(),
        );
        let limiter = Arc::new(Limiter::new(LimitOptions::default(), MetricsMemory::own()));
        let provider = Arc::new(FakeProvider::with_scripts(scripts));
        let mut engine = TurnEngine::new(
            Arc::clone(&self.store),
            config,
            limiter,
            provider.clone(),
            TurnOptions::default(),
            MetricsTurn::own(),
        )
        .with_pause(Arc::new(NoWait))
        .with_summary(poph_agent::summary::SummaryOptions {
            active: false,
            ..poph_agent::summary::SummaryOptions::default()
        })
        .with_g9_metrics(MetricsG9::own());
        let registration = poph_agent::turn::register_flow_tools(
            poph_agent::turn::DefaultRegistry::new(),
            Arc::clone(&self.store),
            &flows.clone().unwrap_or_default(),
        );
        let registration =
            poph_agent::turn::register_closing_tool(registration, Arc::clone(&self.store));
        engine = engine.with_tools(Arc::new(registration));
        if let Some(adjustments) = flows {
            engine = engine.with_flows(&adjustments);
        }
        if let Some(jev) = jev {
            engine = engine.with_jev(jev);
        }
        (engine, provider)
    }

    async fn turn(
        &self,
        engine: &TurnEngine,
        conversation: ConversationId,
        trigger: MessageId,
    ) -> TurnSummary {
        engine
            .run(
                TurnInput::new(self.org, conversation, trigger),
                &mut NoopObserver,
            )
            .await
            .expect("o turno roda")
    }

    fn case(&self, conversation: ConversationId) -> poph_store::Case {
        self.store
            .cases()
            .by_conversation(self.org, conversation)
            .expect("reads the Case")
            .expect("the conversation has a Case")
    }

    fn execution(&self, conversation: ConversationId) -> poph_store::Execution {
        self.store
            .executions()
            .from_case(self.org, self.case(conversation).id, 20)
            .expect("reads the executions")
            .into_iter()
            .next()
            .expect("the Case has an execution")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn text(content: &str) -> Script {
    Script::Events(vec![
        LlmEvent::Text(content.to_owned()),
        LlmEvent::Usage(Usage {
            input: 10,
            output: 5,
        }),
        LlmEvent::End(FinishReason::Completed),
    ])
}

fn call(name: &str, arguments: Value) -> Script {
    Script::Events(vec![
        LlmEvent::Tool(ToolCall {
            id: "chamada-1".to_owned(),
            name: name.to_owned(),
            arguments,
        }),
        LlmEvent::End(FinishReason::Completed),
    ])
}

fn gates_with_g9() -> JevGates {
    JevGates {
        g9: true,
        ..JevGates::default()
    }
}

fn jev_engine(jev: Arc<FakeJev>) -> Arc<JevEngine> {
    Arc::new(JevEngine::new(jev, gates_with_g9(), "jev-latest"))
}

fn choices(items: &[(&str, &str)]) -> std::collections::BTreeMap<String, String> {
    items
        .iter()
        .map(|(id, choice)| ((*id).to_owned(), (*choice).to_owned()))
        .collect()
}

const VISIT: &str = include_str!("../../../tests/flows/examples/schedule_visit.star");
const TRIAGEM: &str = include_str!("../../../tests/flows/examples/triage_support.star");
const DELIVERY: &str = include_str!("../../../tests/flows/examples/confirm_delivery.star");
const TOKEN: &str = "pophg_fx35_ficticio";

async fn api(c: &Scenario) -> String {
    use argon2::password_hash::{PasswordHasher, SaltString};
    let sal = SaltString::generate(&mut rand_core::OsRng);
    let hash = argon2::Argon2::default()
        .hash_password(TOKEN.as_bytes(), &sal)
        .unwrap()
        .to_string();
    let mut config = poph_types::HarnessConfig::default();
    config.admin.global_tokens = vec![poph_types::config::GlobalTokenConfig {
        label: "teste".into(),
        hash,
    }];
    let state = poph_server::ServerState::new(Arc::clone(&c.store), config).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = poph_server::serve_at(listener, state, std::future::pending::<()>()).await;
    });
    format!("http://{address}")
}

async fn get_api(base: &str, c: &Scenario, path: &str) -> Value {
    let url = format!("{base}/admin/v1/orgs/{}/cases/{}", c.org, path);
    let reply = reqwest::Client::new()
        .get(url)
        .bearer_auth(TOKEN)
        .send()
        .await
        .unwrap();
    assert!(reply.status().is_success(), "{}", reply.status());
    reply.json().await.unwrap()
}

async fn run(
    c: &Scenario,
    conversation: ConversationId,
    slug: &str,
    scripts: Vec<Script>,
) -> Arc<FakeProvider> {
    let jev = Arc::new(FakeJev::with_choices(choices(&[(
        "g9_iniciar_fluxo",
        slug,
    )])));
    let (engine, provider) = c.engine(scripts, Some(jev_engine(jev)), Some(FlowsConfig::default()));
    let message = c.speak(conversation, "Fictional order for the test");
    assert_eq!(
        c.turn(&engine, conversation, message).await.state,
        TurnState::Completed
    );
    provider
}

#[tokio::test]
async fn example_visit_with_jev_fields_and_http_history() {
    let c = Scenario::fresh("fx35-visita");
    c.create_flow("schedule_visit", "Schedule visit", VISIT, true);
    let conversation = c.conversation();
    let provider = run(
        &c,
        conversation,
        "schedule_visit",
        vec![
            call(
                "fluxo_executar_acao",
                json!({"action":"confirm","fields":{"address":"Example Street 1","period":"afternoon"}}),
            ),
            call("fluxo_executar_acao", json!({"action":"ok","fields":{}})),
            text("Visit agreed."),
        ],
    )
    .await;
    let requests = provider.received();
    assert!(format!("{:?}", requests[0].messages).contains("Collect the details"));
    let base = api(&c).await;
    let case = c.case(conversation);
    let body = get_api(&base, &c, &case.id.to_string()).await;
    assert_eq!(body["status"], "open");
    let run = &body["executions"][0];
    assert_eq!(run["status"], "completed", "{body}");
    assert_eq!(run["result"], "Visit scheduled");
    assert_eq!(run["steps"][0]["no_id"], "collect");
    assert_eq!(run["steps"][0]["data"]["address"], "Example Street 1");
    assert_eq!(run["steps"][0]["data"]["period"], "afternoon");
    assert_eq!(run["steps"][0]["actors_that_acted"], json!(["agent"]));
    assert_eq!(run["steps"][1]["no_id"], "confirmation");
    let events = get_api(&base, &c, &format!("{}/events", case.id)).await;
    assert!(events["items"].as_array().unwrap().len() >= 3, "{events}");
}

#[tokio::test]
async fn example_triage_exercises_both_branches() {
    for (label, summary, afeta, expected) in [
        ("grave", "the system does not open", "yes", "urgent"),
        ("leve", "a simple question", "yes", "normal"),
        ("without-impact", "the system does not open", "no", "normal"),
    ] {
        let c = Scenario::fresh(label);
        c.create_flow("triagem_suporte", "Triagem de suporte", TRIAGEM, true);
        let conversation = c.conversation();
        run(
            &c,
            conversation,
            "triagem_suporte",
            vec![
                call(
                    "fluxo_executar_acao",
                    json!({"action":"recorded","fields":{"summary":summary,"affects_now":afeta}}),
                ),
                text("Entendido."),
            ],
        )
        .await;
        assert_eq!(c.execution(conversation).current_node, expected);
        let base = api(&c).await;
        let case = c.case(conversation);
        let events = get_api(&base, &c, &format!("{}/events", case.id)).await;
        assert!(events.to_string().contains("decision_resolved"), "{events}");
    }
}

async fn fake_evolution() -> (String, Arc<std::sync::Mutex<Vec<Value>>>) {
    use axum::{Json, Router, extract::State, routing::post};
    let sends = Arc::new(std::sync::Mutex::new(Vec::new()));
    async fn send(
        State(sends): State<Arc<std::sync::Mutex<Vec<Value>>>>,
        Json(body): Json<Value>,
    ) -> Json<Value> {
        sends.lock().unwrap().push(body);
        Json(json!({"key":{"id":"ficticio"}}))
    }
    let router = Router::new()
        .route("/message/sendText/{instance}", post(send))
        .with_state(Arc::clone(&sends));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    (format!("http://{address}"), sends)
}

#[tokio::test]
async fn example_single_notification_and_transfer_with_open_case() {
    use poph_evolution::{ATTACHMENT_CAP, ConfigEvolution, EvolutionClient};
    use poph_server::{
        evolution::EvolutionChannel,
        flow_effects::{FlowEffectOptions, FlowEffects},
        whatsapp_output::{WhatsAppOutput, WhatsAppOutputOptions},
    };
    use poph_types::{IntegrationId, Secret};
    let c = Scenario::fresh("efeitos-fx35");
    c.create_flow("confirmar_entrega", "Confirm delivery", DELIVERY, true);
    c.store
        .departments()
        .create(
            c.org,
            poph_store::NewDepartment {
                name: "Logistics".into(),
                description: String::new(),
            },
        )
        .unwrap();
    let integration: IntegrationId = c
        .store
        .create_integration(c.org, c.agent, "whatsapp".into(), "active".into())
        .unwrap()
        .id
        .parse()
        .unwrap();
    let (url, sends) = fake_evolution().await;
    let channel = EvolutionChannel {
        org: c.org,
        instance: "teste".into(),
        integration: integration,
        secret: None,
        client: Some(
            EvolutionClient::new(
                ConfigEvolution::new(url, "teste", Secret::new("ficticia".into())).unwrap(),
            )
            .unwrap(),
        ),
        attachment_limit: ATTACHMENT_CAP,
    };
    let channels = vec![channel];
    let effects = FlowEffects::new(
        Arc::clone(&c.store),
        &channels,
        c.dir.join("blobs"),
        None,
        FlowEffectOptions::default(),
    );
    let output = WhatsAppOutput::new(
        Arc::clone(&c.store),
        &channels,
        c.dir.join("blobs"),
        WhatsAppOutputOptions::default(),
    );
    let conversation = |peer: &str| {
        c.store
            .conversations()
            .create(
                c.org,
                NewConversation {
                    agent_id: c.agent,
                    integration_id: Some(integration),
                    channel: "whatsapp".into(),
                    external_peer: Some(peer.into()),
                    target_department: None,
                },
            )
            .unwrap()
            .id
    };
    let first = conversation("5511999990001");
    run(
        &c,
        first,
        "confirmar_entrega",
        vec![
            call(
                "fluxo_executar_acao",
                json!({"action":"located","fields":{"order":"1234"}}),
            ),
            text("Vou verificar."),
        ],
    )
    .await;
    effects.cycle_for_org(c.org).await.unwrap();
    output.cycle().await.unwrap();
    run(
        &c,
        first,
        "confirmar_entrega",
        vec![
            call(
                "fluxo_executar_acao",
                json!({"action":"confirmed","fields":{"received":"yes"}}),
            ),
            text("Completed."),
        ],
    )
    .await;
    effects.cycle_for_org(c.org).await.unwrap();
    output.cycle().await.unwrap();
    effects.cycle_for_org(c.org).await.unwrap();
    output.cycle().await.unwrap();
    let sent_items = sends.lock().unwrap().clone();
    assert_eq!(
        sent_items
            .iter()
            .filter(|v| v["number"] == "5521999990000")
            .count(),
        1,
        "{sent_items:?}"
    );
    assert!(
        sent_items
            .iter()
            .any(|v| v["text"].as_str().unwrap_or("").contains("order 1234")),
        "{sent_items:?}"
    );
    let second = conversation("5511999990002");
    run(
        &c,
        second,
        "confirmar_entrega",
        vec![
            call(
                "fluxo_executar_acao",
                json!({"action":"located","fields":{"order":"5678"}}),
            ),
            call(
                "fluxo_executar_acao",
                json!({"action":"not_received","fields":{"received":"no"}}),
            ),
            call(
                "fluxo_executar_acao",
                json!({"action":"recorded","fields":{}}),
            ),
            text("Encaminhado."),
        ],
    )
    .await;
    effects.cycle_for_org(c.org).await.unwrap();
    assert_eq!(
        c.store.conversations().get(c.org, second).unwrap().status,
        ConversationStatus::Transferred
    );
    assert_eq!(c.case(second).status, RecordStatus::Open);
    let base = api(&c).await;
    let events = get_api(&base, &c, &format!("{}/events", c.case(second).id)).await;
    assert!(
        events.to_string().contains("service_transferred"),
        "{events}"
    );
}

#[tokio::test]
async fn old_revision_human_action_and_two_flows_in_same_case() {
    let c = Scenario::fresh("fx35-sequencia");
    let human_visit = VISIT.replace(
        "name = \"Confirm the visit\",",
        "name = \"Confirm the visit\",\n    actors = [\"agent\", \"attendant\"],",
    );
    let flow = c.create_flow("schedule_visit", "Schedule visit", &human_visit, true);
    c.create_flow("triagem_suporte", "Triagem de suporte", TRIAGEM, true);
    let conversation = c.conversation();
    run(
        &c,
        conversation,
        "schedule_visit",
        vec![
            call(
                "fluxo_executar_acao",
                json!({"action":"confirm","fields":{"address":"Test Street","period":"afternoon"}}),
            ),
            text("Confirme."),
        ],
    )
    .await;
    let previous = c.execution(conversation);
    let fresh_source = human_visit.replace("Visit scheduled", "Result of the new version");
    let compiled = compile(&fresh_source, &Limits::default());
    let ir = compiled.ir().unwrap();
    let version = c.store.flows().get(c.org, flow).unwrap().version;
    let new_item = c
        .store
        .revisions()
        .publish_revision(
            c.org,
            flow,
            RevisionPublication {
                expected: version,
                source: fresh_source,
                definition_json: ir.to_json(),
                schema_version: Some(ir.schema_version),
                resolutions_json: "{}".into(),
                actor_kind: "system".into(),
                actor_id: None,
            },
        )
        .unwrap();
    assert_ne!(new_item.id, previous.revision_id);
    let base = api(&c).await;
    let case = c.case(conversation);
    let url = format!(
        "{base}/admin/v1/orgs/{}/cases/{}/flow-runs/{}/actions",
        c.org, case.id, previous.id
    );
    let reply = reqwest::Client::new()
        .post(url)
        .bearer_auth(TOKEN)
        .header("If-Match", previous.version.to_string())
        .json(&json!({"action":"ok", "fields":{}, "idempotency_key":"humano-fx35"}))
        .send()
        .await
        .unwrap();
    let status = reply.status();
    let body: Value = reply.json().await.unwrap();
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert_eq!(body["result"], "Visit scheduled");
    run(
        &c,
        conversation,
        "triagem_suporte",
        vec![
            call(
                "fluxo_executar_acao",
                json!({"action":"recorded","fields":{"summary":"erro simples","affects_now":"no"}}),
            ),
            call(
                "fluxo_executar_acao",
                json!({"action":"forwarded","fields":{}}),
            ),
            text("Done."),
        ],
    )
    .await;
    let history = get_api(&base, &c, &case.id.to_string()).await;
    let runs = history["executions"].as_array().unwrap();
    assert_eq!(runs.len(), 2, "{history}");
    let visit = runs
        .iter()
        .find(|r| r["id"] == previous.id.to_string())
        .unwrap();
    assert_eq!(visit["revision_id"], previous.revision_id.to_string());
    assert_eq!(visit["result"], "Visit scheduled");
    assert_eq!(visit["steps"][1]["actors_that_acted"], json!(["attendant"]));
    assert!(runs.iter().any(|r| r["result"] == "Normal"));
    let events = get_api(&base, &c, &format!("{}/events", case.id)).await;
    assert!(events.to_string().contains("attendant"), "{events}");
}

#[tokio::test]
async fn jev_failure_reserve_starts_allowed_and_refuses_not_released() {
    let c = Scenario::fresh("fx35-reserva");
    let allowed = c.create_flow("schedule_visit", "Schedule visit", VISIT, true);
    c.create_flow("triagem_suporte", "Triagem de suporte", TRIAGEM, false);
    let conversation = c.conversation();
    let jev = Arc::new(FakeJev::failing(poph_jev::JevError::Network(
        "unavailable in the test".into(),
    )));
    let (engine, provider) = c.engine(
        vec![
            call("fluxo_iniciar", json!({"fluxo_id":"triagem_suporte"})),
            call("fluxo_iniciar", json!({"fluxo_id":"schedule_visit"})),
            text("Certo."),
        ],
        Some(jev_engine(jev)),
        Some(FlowsConfig::default()),
    );
    let message = c.speak(conversation, "Quero agendar");
    c.turn(&engine, conversation, message).await;
    let requests = provider.received();
    assert!(requests[0].tools.iter().any(|f| f.name == "fluxo_iniciar"));
    assert!(!format!("{:?}", requests[0].messages).contains("triagem_suporte"));
    assert!(format!("{:?}", requests[1].messages).contains("is not among the ones released"));
    assert_eq!(c.execution(conversation).current_node, "collect");
    let runs = c
        .store
        .executions()
        .from_case(c.org, c.case(conversation).id, 20)
        .unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].flow_id, allowed);
}

#[tokio::test]
async fn agent_closing_and_next_message_open_new_case() {
    let c = Scenario::fresh("fx35-encerrar");
    c.habilitar(&["atendimento_encerrar"]);
    let integration = c
        .store
        .create_integration(c.org, c.agent, "whatsapp".into(), "active".into())
        .unwrap()
        .id
        .parse()
        .unwrap();
    let input = |id: &str| poph_store::NewChannelInboxItem {
        integration_id: integration,
        agent_id: c.agent,
        channel: "whatsapp".into(),
        external_id: id.into(),
        peer: "5511999990001".into(),
        event_json: "{}".into(),
        text: "Hello".into(),
        attachments: vec![],
        customer_name: None,
    };
    let message = c
        .store
        .inbox()
        .receive_from_channel(c.org, input("fx35-1"))
        .unwrap()
        .message;
    let conversation = message.conversation_id;
    let case = c.case(conversation);
    let (engine, _) = c.engine(
        vec![
            call("atendimento_encerrar", json!({"reason":"resolvido"})),
            text("See you soon."),
        ],
        None,
        Some(FlowsConfig::default()),
    );
    c.turn(&engine, conversation, message.id).await;
    assert_eq!(c.case(conversation).status, RecordStatus::Closed);
    let next = c
        .store
        .inbox()
        .receive_from_channel(c.org, input("fx35-2"))
        .unwrap()
        .message;
    assert_ne!(next.conversation_id, conversation);
    assert_ne!(c.case(next.conversation_id).id, case.id);
    let base = api(&c).await;
    assert_eq!(
        get_api(&base, &c, &case.id.to_string()).await["status"],
        "closed"
    );
}

#[tokio::test]
async fn turn_counters_count_one_open_and_one_completion() {
    let c = Scenario::fresh("fx40-turno");
    let registration = poph_types::Registry::new();
    let metrics = poph_server::flow_metrics::FlowMetrics::register(&registration)
        .expect("the flow catalog records");
    c.store
        .publish_execution_metrics(metrics.execution_metrics());

    c.create_flow("schedule_visit", "Schedule visit", VISIT, true);
    let conversation = c.conversation();
    run(
        &c,
        conversation,
        "schedule_visit",
        vec![
            call(
                "fluxo_executar_acao",
                json!({"action":"confirm","fields":{"address":"Example Street 1","period":"afternoon"}}),
            ),
            call("fluxo_executar_acao", json!({"action":"ok","fields":{}})),
            text("Visit agreed."),
        ],
    )
    .await;

    assert_eq!(
        metrics.started_executions.value(),
        1,
        "the turn opened an execution (G9 before the model)"
    );
    assert_eq!(
        metrics.completed_executions.value(),
        1,
        "the agent actions finished the same execution"
    );
    assert_eq!(metrics.abandoned_executions.value(), 0);
    assert_eq!(metrics.failed_executions.value(), 0);
    assert_eq!(metrics.rule_errors.value(), 0);
}
