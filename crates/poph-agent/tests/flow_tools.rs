use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsG9, MetricsMemory, MetricsTurn};
use poph_agent::turn::{
    FuturePause, NoopObserver, Pause, TurnEngine, TurnInput, TurnOptions, TurnSummary,
};
use poph_core::llm::{
    FakeProvider, FinishReason, LlmEvent, Message, Request, Script, ToolCall, Usage,
};
use poph_flows::{Limites, compile};
use poph_jev::{FakeJev, G9_NONE, JevEngine};
use poph_store::{
    AgentChange, ConversationStatus, Direction, NewAgent, NewConversation, NewFlow, NewMessage,
    NewOrg, RevisionPublication, Role, Store, TurnState,
};
use poph_types::{
    AgentId, ClosedBy, ConversationId, ExecutionStatus, FlowsConfig, JevGates, MessageId, OrgId,
    RecordEventKind, RecordStatus,
};
use serde_json::{Value, json};

struct NoWait;

impl Pause for NoWait {
    fn wait(&self, _duration: Duration) -> FuturePause {
        Box::pin(async {})
    }
}

const SCRIPT: &str = r#"flow(
    id = "agendar_visita",
    name = "Schedule visit",
    start = "coleta",
    trigger = trigger(when = "The client wants to schedule a technical visit."),
)

step(
    id = "coleta",
    name = "Collection",
    instruction = "Ask for the client name.",
    fields = [field("nome", "Name", required = True)],
    actions = [
        action(
            "seguir",
            "Follow",
            requires = ["nome"],
            goes_to = "confirmacao",
            effects = [message_to_customer("I will confirm your visit shortly.")],
        ),
    ],
)

step(
    id = "confirmacao",
    name = "Confirmation",
    instruction = "Confirm the visit with the client.",
    actions = [
        action(
            "confirmar",
            "Confirm",
            goes_to = end("pronto", result = "Visit scheduled", ends_service = True),
        ),
    ],
)
"#;

const SCRIPT_B: &str = r#"flow(
    id = "confirmar_dados",
    name = "Confirmar dados",
    start = "dados",
)

step(
    id = "dados",
    name = "Dados",
    actions = [action("seguir", "Follow", goes_to = end("pronto"))],
)
"#;

const ALL: [&str; 3] = [
    poph_agent::turn::NAME_RUN_ACTION,
    poph_agent::turn::NAME_ABANDON,
    poph_agent::turn::NAME_TOOL_START,
];

struct Scenario {
    folder: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    agente: AgentId,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "poph-fx24-{label}-{}-{}",
            std::process::id(),
            AgentId::generate()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("pasta do teste");
        let store = Arc::new(
            Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
                .expect("abre o banco"),
        );
        let org = store
            .orgs()
            .create(NewOrg {
                name: format!("Org {label}"),
                slug: format!("org-{label}-{}", AgentId::generate()),
                config_json: "{}".to_owned(),
            })
            .expect("cria a org")
            .id;
        let agente = store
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
            .expect("cria o agente")
            .id;
        let scenario = Self {
            folder,
            store,
            org,
            agente,
        };
        scenario.habilitar(&ALL);
        scenario
    }

    fn habilitar(&self, tools: &[&str]) {
        let structured = json!({
            "tools": tools
                .iter()
                .map(|nome| json!({ "name": nome, "enabled": true }))
                .collect::<Vec<_>>()
        })
        .to_string();
        let current = self.store.instructions().version(self.org, self.agente);
        let expected = match current {
            Ok(Some(versao)) => versao,
            _ => 0,
        };
        self.store
            .instructions()
            .save(
                self.org,
                self.agente,
                expected,
                &structured,
                "# Bia\n\nYou are the FixProLar attendant.",
                true,
            )
            .expect("writes the instructions");
    }

    fn fluxo(&self) -> poph_types::FlowId {
        self.create_flow("agendar_visita", "Agendar visita", SCRIPT, true)
    }

    fn create_flow(
        &self,
        slug: &str,
        nome: &str,
        script: &str,
        release: bool,
    ) -> poph_types::FlowId {
        let fluxo = self
            .store
            .flows()
            .create(
                self.org,
                NewFlow {
                    slug: slug.to_owned(),
                    name: nome.to_owned(),
                    description: String::new(),
                    rascunho_fonte: script.to_owned(),
                },
            )
            .expect("cria o fluxo");
        let compiled = compile(script, &Limites::default());
        let ir = compiled.ir().expect("o script do teste compila");
        self.store
            .revisions()
            .publish_revision(
                self.org,
                fluxo.id,
                RevisionPublication {
                    expected: fluxo.version,
                    fonte: script.to_owned(),
                    definicao_json: serde_json::to_string(ir).expect("IR em JSON"),
                    schema_versao: Some(ir.schema_version),
                    resolucoes_json: "{}".to_owned(),
                    ator_tipo: "system".to_owned(),
                    actor_id: None,
                },
            )
            .expect("publishes the revision");
        if release {
            self.store
                .flows()
                .release(self.org, self.agente, fluxo.id)
                .expect("libera o fluxo");
        }
        fluxo.id
    }

    fn desativar(&self, fluxo: poph_types::FlowId) {
        let current = self
            .store
            .flows()
            .get(self.org, fluxo)
            .expect("reads the flow");
        self.store
            .flows()
            .update(
                self.org,
                fluxo,
                current.version,
                poph_store::FlowChange {
                    status: Some(poph_store::Status::Inactive),
                    ..poph_store::FlowChange::default()
                },
            )
            .expect("desativa o fluxo");
    }

    fn conversa(&self) -> ConversationId {
        self.store
            .conversations()
            .create(
                self.org,
                NewConversation {
                    agent_id: self.agente,
                    integration_id: None,
                    canal: "cli".to_owned(),
                    peer_externo: Some("fictional-client".to_owned()),
                    target_department: None,
                },
            )
            .expect("abre a conversa")
            .id
    }

    fn say(&self, conversa: ConversationId, texto: &str) -> MessageId {
        self.store
            .messages()
            .write(
                self.org,
                NewMessage {
                    conversation_id: conversa,
                    direction: Direction::Inbound,
                    role: Role::User,
                    texto: texto.to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                    origin: poph_store::Origin::Agente,
                    author_name: None,
                },
            )
            .expect("grava a mensagem")
            .id
    }

    fn engine(
        &self,
        scripts: Vec<Script>,
        jev: Option<Arc<JevEngine>>,
        fluxos: Option<FlowsConfig>,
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
            &fluxos.clone().unwrap_or_default(),
        );
        let registration =
            poph_agent::turn::register_closing_tool(registration, Arc::clone(&self.store));
        engine = engine.with_tools(Arc::new(registration));
        if let Some(adjustments) = fluxos {
            engine = engine.with_flows(&adjustments);
        }
        if let Some(jev) = jev {
            engine = engine.with_jev(jev);
        }
        (engine, provider)
    }

    async fn turno(
        &self,
        engine: &TurnEngine,
        conversa: ConversationId,
        gatilho: MessageId,
    ) -> TurnSummary {
        engine
            .run(
                TurnInput::new(self.org, conversa, gatilho),
                &mut NoopObserver,
            )
            .await
            .expect("o turno roda")
    }

    fn ficha(&self, conversa: ConversationId) -> poph_store::Ficha {
        self.store
            .cases()
            .by_conversation(self.org, conversa)
            .expect("reads the case")
            .expect("a conversa tem Ficha")
    }

    fn active(&self, conversa: ConversationId) -> Option<poph_store::Execution> {
        self.store
            .executions()
            .active_of_case(self.org, self.ficha(conversa).id)
            .expect("reads the active execution")
    }

    fn execution(&self, conversa: ConversationId) -> poph_store::Execution {
        self.store
            .executions()
            .from_case(self.org, self.ficha(conversa).id, 20)
            .expect("reads the executions")
            .into_iter()
            .next()
            .expect("the case has an execution")
    }

    fn events(&self, conversa: ConversationId) -> Vec<poph_store::RecordEvent> {
        self.store
            .cases()
            .events(self.org, self.ficha(conversa).id, None, 50)
            .expect("reads the events")
    }

    fn pending(&self) -> Vec<poph_store::FlowEffect> {
        self.store
            .effects()
            .list_pending(self.org, 20)
            .expect("reads the effect queue")
    }

    fn messages(&self, conversa: ConversationId) -> Vec<poph_store::Mensagem> {
        self.store
            .messages()
            .list(self.org, conversa, poph_store::Page::with_limit(50))
            .expect("lista as mensagens")
    }

    fn turn_stored(&self, conversa: ConversationId) -> poph_store::Turno {
        self.store
            .turns()
            .list(self.org, conversa, poph_store::Page::with_limit(5))
            .expect("lista os turnos")
            .into_iter()
            .next()
            .expect("there is a recorded turn")
    }

    fn calls(&self, conversa: ConversationId) -> Vec<Value> {
        let turno = self.turn_stored(conversa);
        let registration: Value =
            serde_json::from_str(&turno.tools_json).expect("tools_json is JSON");
        registration["chamadas"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }

    fn ajustar(&self, change: AgentChange) {
        let current = self
            .store
            .agents()
            .get(self.org, self.agente)
            .expect("reads the agent");
        self.store
            .agents()
            .update(self.org, self.agente, current.version, change)
            .expect("ajusta o agente");
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn texto(content: &str) -> Script {
    Script::Events(vec![
        LlmEvent::Texto(content.to_owned()),
        LlmEvent::Usage(Usage {
            input: 10,
            saida: 5,
        }),
        LlmEvent::Fim(FinishReason::Completed),
    ])
}

fn call(nome: &str, arguments: Value) -> Script {
    Script::Events(vec![
        LlmEvent::Tool(ToolCall {
            id: "chamada-1".to_owned(),
            nome: nome.to_owned(),
            arguments,
        }),
        LlmEvent::Fim(FinishReason::Completed),
    ])
}

fn two_calls(first: (&str, Value), second_one: (&str, Value)) -> Script {
    Script::Events(vec![
        LlmEvent::Tool(ToolCall {
            id: "chamada-1".to_owned(),
            nome: first.0.to_owned(),
            arguments: first.1,
        }),
        LlmEvent::Tool(ToolCall {
            id: "chamada-2".to_owned(),
            nome: second_one.0.to_owned(),
            arguments: second_one.1,
        }),
        LlmEvent::Fim(FinishReason::Completed),
    ])
}

fn gates_with_g9() -> JevGates {
    JevGates {
        g9: true,
        ..JevGates::default()
    }
}

fn engine_judge(jev: Arc<FakeJev>) -> Arc<JevEngine> {
    Arc::new(JevEngine::new(jev, gates_with_g9(), "jev-latest"))
}

fn choices(items: &[(&str, &str)]) -> std::collections::BTreeMap<String, String> {
    items
        .iter()
        .map(|(id, choice)| ((*id).to_owned(), (*choice).to_owned()))
        .collect()
}

fn results(request: &Request) -> Vec<String> {
    request
        .messages
        .iter()
        .filter_map(|mensagem| match mensagem {
            Message::Resultado { content, .. } => Some(content.clone()),
            _ => None,
        })
        .collect()
}

fn offered(request: &Request) -> Vec<String> {
    request.tools.iter().map(|tool| tool.nome.clone()).collect()
}

async fn turn_with_flow(
    scenario: &Scenario,
    scripts: Vec<Script>,
    conversa: ConversationId,
) -> (Arc<FakeProvider>, TurnSummary) {
    let jev = Arc::new(FakeJev::with_choices(choices(&[(
        "g9_iniciar_fluxo",
        "agendar_visita",
    )])));
    let (engine, provider) = scenario.engine(
        scripts,
        Some(engine_judge(jev)),
        Some(FlowsConfig::default()),
    );
    let gatilho = scenario.say(conversa, "I wanted to schedule a technical visit");
    let summary = scenario.turno(&engine, conversa, gatilho).await;
    (provider, summary)
}

#[tokio::test]
async fn action_validates_advances_reply_says_step_new() {
    let scenario = Scenario::new("avanca");
    scenario.fluxo();
    let conversa = scenario.conversa();
    let (provider, summary) = turn_with_flow(
        &scenario,
        vec![
            call(
                "fluxo_executar_acao",
                json!({"acao": "seguir", "campos": {"nome": "Ana Teste"}}),
            ),
            texto("Pronto, Ana! Visita confirmada."),
        ],
        conversa,
    )
    .await;
    assert_eq!(summary.estado, TurnState::Completed);

    let execution = scenario.execution(conversa);
    assert_eq!(execution.no_atual, "confirmacao");
    assert_eq!(execution.status, ExecutionStatus::Active);

    let requests = provider.received();
    assert_eq!(requests.len(), 2, "one tool round and the final answer");
    assert!(
        offered(&requests[0]).contains(&"fluxo_executar_acao".to_owned()),
        "with an active execution the tool is offered: {:?}",
        offered(&requests[0])
    );
    let resultado = results(&requests[1])
        .into_iter()
        .next()
        .expect("o modelo recebeu o resultado da ferramenta");
    assert!(resultado.contains("moved forward"), "{resultado}");
    assert!(resultado.contains("Confirmation"), "{resultado}");
    assert!(resultado.contains("`confirmar`"), "{resultado}");
    assert!(
        resultado.contains("scheduled a message of its own"),
        "a resposta avisa do efeito enfileirado: {resultado}"
    );

    let events = scenario.events(conversa);
    let acao = events
        .iter()
        .find(|evento| evento.tipo == RecordEventKind::ActionExecuted)
        .expect("there is the acao_executada event");
    assert_eq!(acao.ator_tipo, poph_types::EventActor::Agent);

    let pending = scenario.pending();
    assert_eq!(pending.len(), 1, "um efeito na fila");
    assert_eq!(pending[0].tipo, "mensagem_ao_cliente");
    let saida: Vec<_> = scenario
        .messages(conversa)
        .into_iter()
        .filter(|mensagem| mensagem.direction == Direction::Outbound)
        .collect();
    assert_eq!(
        saida.len(),
        1,
        "only the agent reply went to the conversation"
    );
    assert!(saida[0].texto.contains("Pronto, Ana!"));

    let calls = scenario.calls(conversa);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["nome"], "fluxo_executar_acao");
    assert_eq!(calls[0]["estado"], "executada");
}

#[tokio::test]
async fn field_missing_returns_list_nothing_changes() {
    let scenario = Scenario::new("campo");
    scenario.fluxo();
    let conversa = scenario.conversa();
    let (provider, _) = turn_with_flow(
        &scenario,
        vec![
            call("fluxo_executar_acao", json!({"acao": "seguir"})),
            texto("Can you tell me your name?"),
        ],
        conversa,
    )
    .await;

    let resultado = results(&provider.received()[1])
        .into_iter()
        .next()
        .expect("the model received the refusal");
    assert!(
        resultado.contains("requires field `nome`"),
        "the refusal says which field is missing: {resultado}"
    );
    assert!(
        resultado.contains("Required fields missing: `nome`"),
        "and the step description repeats the list: {resultado}"
    );

    let execution = scenario.execution(conversa);
    assert_eq!(execution.no_atual, "coleta");
    assert_eq!(
        execution.version, 1,
        "the version does not move on a refusal"
    );
    assert!(
        scenario
            .events(conversa)
            .iter()
            .all(|evento| evento.tipo != RecordEventKind::ActionExecuted),
        "no action event recorded"
    );
    assert!(scenario.pending().is_empty(), "nenhum efeito enfileirado");
}

#[tokio::test]
async fn action_missing_returns_valid_nothing_changes() {
    let scenario = Scenario::new("inexistente");
    scenario.fluxo();
    let conversa = scenario.conversa();
    let (provider, _) = turn_with_flow(
        &scenario,
        vec![
            call("fluxo_executar_acao", json!({"acao": "cancel_all"})),
            texto("Right, I will not schedule anything."),
        ],
        conversa,
    )
    .await;

    let resultado = results(&provider.received()[1])
        .into_iter()
        .next()
        .expect("the model received the refusal");
    assert!(resultado.contains("`cancel_all`"), "{resultado}");
    assert!(
        resultado.contains("valid: `seguir`") || resultado.contains("Valid actions: `seguir`"),
        "the refusal brings the valid actions: {resultado}"
    );
    let execution = scenario.execution(conversa);
    assert_eq!(execution.version, 1);
    assert_eq!(execution.no_atual, "coleta");
}

#[tokio::test]
async fn tool_disabled_agent_refused_without_run() {
    let scenario = Scenario::new("desabilitada");
    scenario.habilitar(&["fluxo_abandonar"]);
    scenario.fluxo();
    let conversa = scenario.conversa();
    let (provider, _) = turn_with_flow(
        &scenario,
        vec![
            call(
                "fluxo_executar_acao",
                json!({"acao": "seguir", "campos": {"nome": "Ana Teste"}}),
            ),
            texto("No problem."),
        ],
        conversa,
    )
    .await;

    let names = offered(&provider.received()[0]);
    assert!(
        !names.contains(&"fluxo_executar_acao".to_owned()),
        "only the enabled one is offered: {names:?}"
    );
    assert!(names.contains(&"fluxo_abandonar".to_owned()), "{names:?}");

    let resultado = results(&provider.received()[1])
        .into_iter()
        .next()
        .expect("the model received the refusal");
    assert!(resultado.contains("is not enabled"), "{resultado}");

    let calls = scenario.calls(conversa);
    assert_eq!(calls[0]["estado"], "recusada");
    assert_eq!(calls[0]["motivo"], "nao_habilitada");

    let execution = scenario.execution(conversa);
    assert_eq!(execution.no_atual, "coleta", "nada mudou");
    assert_eq!(execution.version, 1);
}

#[tokio::test]
async fn flow_start_appears_reservation_validates_as_g9() {
    let scenario = Scenario::new("iniciar-nenhum");
    scenario.fluxo();
    let conversa = scenario.conversa();
    let jev = Arc::new(FakeJev::with_choices(choices(&[(
        "g9_iniciar_fluxo",
        G9_NONE,
    )])));
    let (engine, provider) = scenario.engine(
        vec![
            call("fluxo_iniciar", json!({"fluxo_id": "agendar_visita"})),
            texto("Certo."),
        ],
        Some(engine_judge(jev)),
        Some(FlowsConfig::default()),
    );
    let gatilho = scenario.say(conversa, "good morning, how are you?");
    scenario.turno(&engine, conversa, gatilho).await;
    let names = offered(&provider.received()[0]);
    assert!(
        !names.contains(&"fluxo_iniciar".to_owned()),
        "with the Jev answering, starting a flow is not up to the model: {names:?}"
    );
    assert!(
        results(&provider.received()[1])[0].contains("is not your decision"),
        "the invented call is refused"
    );
    assert!(scenario.active(conversa).is_none(), "nada iniciou");

    let scenario = Scenario::new("iniciar-reserva");
    scenario.fluxo();
    let conversa = scenario.conversa();
    let (engine, provider) = scenario.engine(
        vec![
            call("fluxo_iniciar", json!({"fluxo_id": "agendar_visita"})),
            texto("Perfeito, vou agendar."),
        ],
        None,
        Some(FlowsConfig::default()),
    );
    let gatilho = scenario.say(conversa, "I wanted to schedule a visit");
    scenario.turno(&engine, conversa, gatilho).await;
    let names = offered(&provider.received()[0]);
    assert!(
        names.contains(&"fluxo_iniciar".to_owned()),
        "on the reservation the tool is offered: {names:?}"
    );
    let active = scenario
        .active(conversa)
        .expect("the model opened the execution");
    assert_eq!(active.no_atual, "coleta");
    let resultado = results(&provider.received()[1])
        .into_iter()
        .next()
        .expect("o modelo recebeu o estado da etapa de entrada");
    assert!(resultado.contains("started"), "{resultado}");
    assert!(resultado.contains("`seguir`"), "{resultado}");
    let started = scenario
        .events(conversa)
        .into_iter()
        .find(|evento| evento.tipo == RecordEventKind::FlowStarted)
        .expect("evento fluxo_iniciado");
    assert_eq!(started.ator_tipo, poph_types::EventActor::Agent);

    let scenario = Scenario::new("iniciar-nao-liberado");
    scenario.create_flow("confirmar_dados", "Confirmar dados", SCRIPT_B, true);
    scenario.create_flow("agendar_visita", "Agendar visita", SCRIPT, false);
    let conversa = scenario.conversa();
    let (engine, provider) = scenario.engine(
        vec![
            call("fluxo_iniciar", json!({"fluxo_id": "agendar_visita"})),
            texto("I did not find that script."),
        ],
        None,
        Some(FlowsConfig::default()),
    );
    let gatilho = scenario.say(conversa, "I wanted to schedule a visit");
    scenario.turno(&engine, conversa, gatilho).await;
    let names = offered(&provider.received()[0]);
    assert!(
        names.contains(&"fluxo_iniciar".to_owned()),
        "the reservation happens through the released flow: {names:?}"
    );
    let resultado = results(&provider.received()[1])
        .into_iter()
        .next()
        .expect("the model received the refusal");
    assert!(
        resultado.contains("is not among the ones released"),
        "{resultado}"
    );
    assert!(scenario.active(conversa).is_none(), "nada iniciou");

    let scenario = Scenario::new("iniciar-inativo");
    let target = scenario.fluxo();
    scenario.desativar(target);
    scenario.create_flow("confirmar_dados", "Confirmar dados", SCRIPT_B, true);
    let conversa = scenario.conversa();
    let (engine, provider) = scenario.engine(
        vec![
            call("fluxo_iniciar", json!({"fluxo_id": "agendar_visita"})),
            texto("That script is offline."),
        ],
        None,
        Some(FlowsConfig::default()),
    );
    let gatilho = scenario.say(conversa, "I wanted to schedule a visit");
    scenario.turno(&engine, conversa, gatilho).await;
    let resultado = results(&provider.received()[1])
        .into_iter()
        .next()
        .expect("the model received the refusal");
    assert!(
        resultado.contains("is inactive and does not start a new execution"),
        "{resultado}"
    );
    assert!(scenario.active(conversa).is_none(), "nada iniciou");
}

#[tokio::test]
async fn key_repeated_not_duplicates_event_nor_effect() {
    let scenario = Scenario::new("chave");
    scenario.fluxo();
    let conversa = scenario.conversa();
    let (_provider, _) = turn_with_flow(
        &scenario,
        vec![
            call(
                "fluxo_executar_acao",
                json!({"acao": "seguir", "campos": {"nome": "Ana Teste"}, "chave_idempotencia": "acao-do-turno-1"}),
            ),
            texto("Certo."),
        ],
        conversa,
    )
    .await;
    let execution = scenario.execution(conversa);
    assert_eq!(execution.no_atual, "confirmacao");
    let events_before = scenario.events(conversa).len();
    let effects_before = scenario.pending().len();
    assert_eq!(effects_before, 1, "the action effect entered once");

    let (engine, provider) = scenario.engine(
        vec![
            call(
                "fluxo_executar_acao",
                json!({"acao": "seguir", "campos": {"nome": "Ana Teste"}, "chave_idempotencia": "acao-do-turno-1"}),
            ),
            texto("De novo."),
        ],
        None,
        Some(FlowsConfig::default()),
    );
    let gatilho = scenario.say(conversa, "how did it turn out?");
    scenario.turno(&engine, conversa, gatilho).await;
    let resultado = results(&provider.received()[1])
        .into_iter()
        .next()
        .expect("the model received the repetition answer");
    assert!(resultado.contains("was already recorded"), "{resultado}");

    let execution = scenario.execution(conversa);
    assert_eq!(execution.no_atual, "confirmacao", "did not move again");
    assert_eq!(execution.version, 2, "the version stayed as it was");
    assert_eq!(scenario.pending().len(), effects_before, "no new effect");
    assert_eq!(
        scenario.events(conversa).len(),
        events_before,
        "no new event"
    );
}

#[tokio::test]
async fn limit_calls_by_message_continues_counting() {
    let scenario = Scenario::new("limite");
    scenario.ajustar(AgentChange {
        max_tools_per_message: Some(1),
        ..AgentChange::default()
    });
    scenario.fluxo();
    let conversa = scenario.conversa();
    let (provider, _) = turn_with_flow(
        &scenario,
        vec![
            two_calls(
                (
                    "fluxo_executar_acao",
                    json!({"acao": "seguir", "campos": {"nome": "Ana Teste"}}),
                ),
                ("fluxo_abandonar", json!({"motivo": "client gave up"})),
            ),
            texto("Certo."),
        ],
        conversa,
    )
    .await;

    let results = results(&provider.received()[1]);
    assert!(
        results
            .iter()
            .any(|texto| texto.contains("limit of 1 tool calls")),
        "the second call is refused by the cap: {results:?}"
    );
    let calls = scenario.calls(conversa);
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1]["estado"], "recusada");
    assert_eq!(calls[1]["motivo"], "limite_de_chamadas");

    let execution = scenario.execution(conversa);
    assert_eq!(execution.no_atual, "confirmacao");
}

#[tokio::test]
async fn abandon_records_reason_not_generates_effect() {
    let scenario = Scenario::new("abandonar");
    scenario.fluxo();
    let conversa = scenario.conversa();
    let (provider, _) = turn_with_flow(
        &scenario,
        vec![
            call(
                "fluxo_abandonar",
                json!({"motivo": "client gave up on the visit"}),
            ),
            texto("No problem, I am here if you need me."),
        ],
        conversa,
    )
    .await;

    let resultado = results(&provider.received()[1])
        .into_iter()
        .next()
        .expect("the model received the confirmation");
    assert!(
        resultado.contains("was already abandoned") || resultado.contains("abandoned"),
        "{resultado}"
    );

    let execution = scenario.execution(conversa);
    assert_eq!(execution.status, ExecutionStatus::Abandoned);
    assert_eq!(
        execution.motivo_fim.as_deref(),
        Some("client gave up on the visit")
    );
    assert!(
        scenario.active(conversa).is_none(),
        "there is no active execution any more"
    );
    assert!(
        scenario.pending().is_empty(),
        "abandonment generates no effect"
    );
    let evento = scenario
        .events(conversa)
        .into_iter()
        .find(|evento| evento.tipo == RecordEventKind::ExecutionAbandoned)
        .expect("evento de abandono");
    assert_eq!(evento.ator_tipo, poph_types::EventActor::Agent);
}

#[tokio::test]
async fn action_ends_service_closes_case() {
    let scenario = Scenario::new("encerra");
    scenario.fluxo();
    let conversa = scenario.conversa();
    let (provider, _) = turn_with_flow(
        &scenario,
        vec![
            call(
                "fluxo_executar_acao",
                json!({"acao": "seguir", "campos": {"nome": "Ana Teste"}}),
            ),
            call("fluxo_executar_acao", json!({"acao": "confirmar"})),
            texto("Visit confirmed, see you then!"),
        ],
        conversa,
    )
    .await;

    let resultado = results(&provider.received()[2])
        .into_iter()
        .last()
        .expect("o modelo recebeu o desfecho");
    assert!(resultado.contains("reached the end"), "{resultado}");

    let ficha = scenario.ficha(conversa);
    assert_eq!(ficha.status, RecordStatus::Closed);
    assert_eq!(ficha.fechada_por, Some(ClosedBy::Flow));
    let conversation_recorded = scenario
        .store
        .conversations()
        .get(scenario.org, conversa)
        .expect("reads the conversation");
    assert_eq!(conversation_recorded.status, ConversationStatus::Closed);
    let execution = scenario.execution(conversa);
    assert_eq!(execution.status, ExecutionStatus::Completed);
    assert_eq!(execution.result.as_deref(), Some("Visit scheduled"));
}

#[tokio::test]
async fn engine_disabled_not_records_nor_offers_tools() {
    let scenario = Scenario::new("desligado");
    scenario.fluxo();
    let conversa = scenario.conversa();
    let (engine, provider) = scenario.engine(
        vec![texto("Hi! How can I help?")],
        None,
        Some(FlowsConfig {
            enabled: false,
            ..FlowsConfig::default()
        }),
    );
    let gatilho = scenario.say(conversa, "oi");
    scenario.turno(&engine, conversa, gatilho).await;
    let names = offered(&provider.received()[0]);
    for tool in ALL {
        assert!(
            !names.contains(&tool.to_owned()),
            "`{tool}` is not offered with the engine disabled: {names:?}"
        );
    }
    let registration = poph_agent::turn::register_flow_tools(
        poph_agent::turn::DefaultRegistry::new(),
        Arc::clone(&scenario.store),
        &FlowsConfig {
            enabled: false,
            ..FlowsConfig::default()
        },
    );
    assert!(
        registration.names().is_empty(),
        "a disabled engine does not register a flow tool: {:?}",
        registration.names()
    );
    let linked = poph_agent::turn::register_flow_tools(
        poph_agent::turn::DefaultRegistry::new(),
        Arc::clone(&scenario.store),
        &FlowsConfig::default(),
    );
    assert_eq!(linked.names().len(), 3, "{:?}", linked.names());

    assert_eq!(scenario.ficha(conversa).status, RecordStatus::Open);
}

#[tokio::test]
async fn close_agent_closes_repetition_idempotent() {
    let c = Scenario::new("fx25-fechar");
    c.habilitar(&["atendimento_encerrar"]);
    c.fluxo();
    let conversa = c.conversa();
    let (provider, summary) = turn_with_flow(
        &c,
        vec![
            two_calls(
                ("atendimento_encerrar", json!({"motivo":"resolved"})),
                ("atendimento_encerrar", json!({"motivo":"resolved"})),
            ),
            texto("Goodbye!"),
        ],
        conversa,
    )
    .await;
    assert_eq!(summary.estado, TurnState::Completed);
    assert!(offered(&provider.received()[0]).contains(&"atendimento_encerrar".to_owned()));
    let replies = results(&provider.received()[1]);
    assert!(
        replies.iter().any(|s| s.contains("already closed")),
        "{replies:?}"
    );
    assert_eq!(
        c.store.conversations().get(c.org, conversa).unwrap().status,
        ConversationStatus::Closed
    );
    let ficha = c.ficha(conversa);
    assert_eq!(ficha.status, RecordStatus::Closed);
    assert_eq!(ficha.fechada_por, Some(ClosedBy::Agent));
    assert_eq!(ficha.fechada_motivo.as_deref(), Some("resolved"));
    assert_eq!(c.execution(conversa).status, ExecutionStatus::Abandoned);
    assert_eq!(
        c.events(conversa)
            .iter()
            .filter(|e| e.tipo == RecordEventKind::RecordClosed)
            .count(),
        1
    );
    assert_eq!(
        c.messages(conversa)
            .iter()
            .filter(|m| m.direction == Direction::Outbound)
            .count(),
        1
    );
    let conn = rusqlite::Connection::open(c.folder.join("harness.db")).unwrap();
    let n: i64 = conn
        .query_row(
            "SELECT count(*) FROM audit_log WHERE action='close' AND entity_id=?1",
            [conversa.to_string()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1);
}

#[tokio::test]
async fn closure_disabled_refused() {
    let c = Scenario::new("fx25-desligada");
    c.habilitar(&[]);
    let conversa = c.conversa();
    let (provider, _) = turn_with_flow(
        &c,
        vec![
            call("atendimento_encerrar", json!({"motivo":"resolved"})),
            texto("Goodbye!"),
        ],
        conversa,
    )
    .await;
    assert!(!offered(&provider.received()[0]).contains(&"atendimento_encerrar".to_owned()));
    assert_eq!(c.calls(conversa)[0]["motivo"], "nao_habilitada");
    assert_eq!(c.ficha(conversa).status, RecordStatus::Open);
}
