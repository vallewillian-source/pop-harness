use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use poph_agent::actors::{ActorOptions, Actors};
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::entry_output::{Flow, FlowOptions, ReceivedMessage};
use poph_agent::library::{self, NAME_TOOL};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsFlow, MetricsMemory, MetricsTurn};
use poph_agent::turn::{
    DefaultRegistry, InternalTool, NoopObserver, ToolContext, ToolRegistry, TurnEngine,
    TurnOptions, TurnProcessor, UseTools,
};
use poph_core::llm::{
    FakeProvider, FinishReason, LlmError, LlmEvent, LlmProvider, Script, ToolCall,
};
use poph_store::{
    LibraryFile, NewAgent, NewConversation, NewLibraryFile, NewOrg, OutboxItem, Store,
};
use poph_types::{
    AgentId, ConversationId, FileId, OrgId, PromptLocale, StructuredInstructions, ToolConfig,
    TurnId,
};
use serde_json::{Value, json};

struct Scenario {
    folder: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    agent: AgentId,
    other_agent: AgentId,
    conversation: ConversationId,
    catalog: FileId,
    proposta: FileId,
}

impl Scenario {
    fn new(label: &str, tools: &[&str]) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "poph-biblioteca-{label}-{}-{}",
            std::process::id(),
            AgentId::generate()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("cria a pasta");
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
        let agent = Self::create_agent(&store, org, label, tools);
        let other_agent = Self::create_agent(&store, org, &format!("{label}-2"), &[]);
        let catalog = Self::file(&store, org, agent, "catalogo.pdf", "service catalog");
        let proposta = Self::file(&store, org, agent, "proposta.pdf", "modelo de proposta");
        let conversation = Self::open_conversation(&store, org, agent);
        Self {
            folder,
            store,
            org,
            agent,
            other_agent,
            conversation,
            catalog,
            proposta,
        }
    }

    fn create_agent(store: &Store, org: OrgId, label: &str, tools: &[&str]) -> AgentId {
        let suffix = AgentId::generate().to_string();
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: format!("Bia {label}"),
                    slug: format!("bia-{label}-{}", &suffix[..8]),
                    ..NewAgent::default()
                },
            )
            .expect("cria o agente")
            .id;
        let structured = StructuredInstructions {
            tools: tools
                .iter()
                .map(|name| ToolConfig {
                    name: (*name).to_owned(),
                    enabled: true,
                    when_to_use: String::new(),
                })
                .collect(),
            ..StructuredInstructions::default()
        };
        store
            .instructions()
            .save(
                org,
                agent,
                0,
                &structured.to_json(),
                "# Bia\n\nYou are the FixProLar attendant.",
                true,
            )
            .expect("writes the instructions");
        agent
    }

    fn file(store: &Store, org: OrgId, agent: AgentId, name: &str, description: &str) -> FileId {
        store
            .library()
            .create(
                org,
                NewLibraryFile {
                    agent_id: agent,
                    name: name.to_owned(),
                    description: description.to_owned(),
                    mime: "application/pdf".to_owned(),
                    size_bytes: 4_096,
                    sha256: "b".repeat(64),
                    blob_path: format!("{org}/{name}"),
                },
            )
            .expect("puts the file in the library")
            .id
    }

    fn open_conversation(store: &Store, org: OrgId, agent: AgentId) -> ConversationId {
        store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: None,
                    channel: "cli".to_owned(),
                    external_peer: None,
                    target_department: None,
                },
            )
            .expect("abre a conversa")
            .id
    }

    fn context(&self, turn: TurnId) -> ToolContext {
        ToolContext {
            org: self.org,
            conversation: self.conversation,
            agent: self.agent,
            turn,
            locale: PromptLocale::En,
            usage: UseTools::new(),
        }
    }

    fn registration(&self) -> DefaultRegistry {
        library::register(DefaultRegistry::new(), Arc::clone(&self.store))
    }

    fn tool(&self) -> Arc<dyn InternalTool> {
        self.registration()
            .tool(NAME_TOOL)
            .expect("ferramenta registrada")
    }

    async fn invoke(&self, turn: TurnId, arguments: Value) -> Result<String, String> {
        self.tool().run(self.context(turn), arguments).await
    }

    fn outputs(&self, turn: TurnId) -> Vec<OutboxItem> {
        self.store
            .outbox()
            .list_pending(self.org, 50)
            .expect("reads the outbox")
            .into_iter()
            .filter(|item| item.turn_id == turn)
            .collect()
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
        let engine = engine.with_tools(Arc::new(self.registration()) as Arc<dyn ToolRegistry>);
        (engine, fake)
    }

    fn say(&self, text: &str) -> poph_types::MessageId {
        self.store
            .messages()
            .write(
                self.org,
                poph_store::NewMessage {
                    conversation_id: self.conversation,
                    direction: poph_store::Direction::Inbound,
                    role: poph_store::Role::User,
                    text: text.to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                    origin: poph_store::Origin::Agent,
                    author_name: None,
                },
            )
            .expect("grava a mensagem")
            .id
    }

    async fn run_turn(&self, engine: &TurnEngine) -> poph_agent::turn::TurnSummary {
        let message = self.say("please send the catalog");
        engine
            .run(
                poph_agent::turn::TurnInput::new(self.org, self.conversation, message),
                &mut NoopObserver,
            )
            .await
            .expect("o turno roda")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn response(text: &str) -> Script {
    Script::Events(vec![
        LlmEvent::Text(text.to_owned()),
        LlmEvent::End(FinishReason::Completed),
    ])
}

fn call(id: &str, arguments: Value) -> Script {
    Script::Events(vec![
        LlmEvent::Tool(ToolCall {
            id: id.to_owned(),
            name: NAME_TOOL.to_owned(),
            arguments,
        }),
        LlmEvent::End(FinishReason::ToolCalls),
    ])
}

fn file_item(item: &OutboxItem) -> Option<Value> {
    serde_json::from_str(&item.content_json).ok()
}

#[tokio::test]
async fn id_other_agent_same_org_refused() {
    let scenario = Scenario::new("other-agent", &[NAME_TOOL]);
    let foreign = Scenario::file(
        &scenario.store,
        scenario.org,
        scenario.other_agent,
        "interno.pdf",
        "documento interno",
    );
    let turn = TurnId::generate();
    let error = scenario
        .invoke(turn, json!({"id": foreign.to_string()}))
        .await
        .expect_err("another agent id is refused");
    assert!(error.contains("there is no file"), "{error}");
    assert!(scenario.outputs(turn).is_empty(), "nada foi enfileirado");
}

#[tokio::test]
async fn id_other_org_refused_same_with_org_forged() {
    let scenario = Scenario::new("other-org", &[NAME_TOOL]);
    let other_org = scenario
        .store
        .orgs()
        .create(NewOrg {
            name: "Other".to_owned(),
            slug: format!("other-{}", AgentId::generate()),
            config_json: "{}".to_owned(),
        })
        .expect("creates the other org");
    let agent_foreign = Scenario::create_agent(&scenario.store, other_org.id, "fora", &[]);
    let file_foreign = Scenario::file(
        &scenario.store,
        other_org.id,
        agent_foreign,
        "segredo.pdf",
        "is not from this org",
    );

    let error = scenario
        .invoke(TurnId::generate(), json!({"id": file_foreign.to_string()}))
        .await
        .expect_err("a file from another org is refused");
    assert!(error.contains("there is no file"), "{error}");

    let turn = TurnId::generate();
    let tool = scenario.tool();
    let mut context = scenario.context(turn);
    context.org = other_org.id;
    let error = tool
        .run(context, json!({"id": scenario.catalog.to_string()}))
        .await
        .expect_err("the own agent id does not count with the org swapped");
    assert!(error.contains("there is no file"), "{error}");
    assert!(scenario.outputs(turn).is_empty());
}

#[tokio::test]
async fn id_missing_returns_error_readable_turn_follows() {
    let scenario = Scenario::new("inexistente", &[NAME_TOOL]);
    let error = scenario
        .invoke(
            TurnId::generate(),
            json!({"id": FileId::generate().to_string()}),
        )
        .await
        .expect_err("a missing id is refused");
    assert!(error.starts_with("error:"), "{error}");
    assert!(error.contains("list of available files"), "{error}");

    let (engine, _fake) = scenario.engine(vec![
        call("c1", json!({"id": FileId::generate().to_string()})),
        response("I did not find that file; I can send you the catalog."),
    ]);
    let summary = scenario.run_turn(&engine).await;
    assert!(summary.text.contains("catalog"), "{}", summary.text);
    let outputs = scenario.outputs(summary.turn);
    assert!(
        outputs.iter().all(|item| item.kind == "text"),
        "nenhum arquivo enfileirado: {outputs:?}"
    );
}

#[tokio::test]
async fn send_enqueues_file_outbox_repeat_not_duplicates() {
    let scenario = Scenario::new("envio", &[NAME_TOOL]);
    let turn = TurnId::generate();
    let first = scenario
        .invoke(turn, json!({"id": scenario.catalog.to_string()}))
        .await
        .expect("enfileira");
    assert!(first.contains("queued for sending"), "{first}");

    let outputs = scenario.outputs(turn);
    assert_eq!(outputs.len(), 1);
    let item = &outputs[0];
    assert_eq!(item.kind, "file");
    let payload = file_item(item).expect("content in JSON");
    assert_eq!(
        payload["blob_ref"],
        json!(format!("{}/catalogo.pdf", scenario.org))
    );
    assert_eq!(payload["file_id"], json!(scenario.catalog.to_string()));
    assert_eq!(payload["mime"], json!("application/pdf"));

    let second = scenario
        .invoke(turn, json!({"id": scenario.catalog.to_string()}))
        .await
        .expect("repetition is accepted");
    assert!(second.contains("was already queued"), "{second}");
    assert_eq!(scenario.outputs(turn).len(), 1);

    scenario
        .invoke(turn, json!({"id": scenario.proposta.to_string()}))
        .await
        .expect("enfileira o segundo");
    assert_eq!(scenario.outputs(turn).len(), 2);
}

#[tokio::test]
async fn turn_complete_sends_file_answers() {
    let scenario = Scenario::new("turno", &[NAME_TOOL]);
    let (engine, _fake) = scenario.engine(vec![
        call("c1", json!({"id": scenario.catalog.to_string()})),
        response("I am sending the catalog."),
    ]);
    let summary = scenario.run_turn(&engine).await;
    let outputs = scenario.outputs(summary.turn);
    let kinds: Vec<&str> = outputs.iter().map(|item| item.kind.as_str()).collect();
    assert!(kinds.contains(&"file"), "{kinds:?}");
    assert!(kinds.contains(&"text"), "{kinds:?}");
}

#[tokio::test]
async fn agent_without_tool_not_receives() {
    let scenario = Scenario::new("without-tool", &[]);
    let (engine, fake) = scenario.engine(vec![response("ok")]);
    scenario.run_turn(&engine).await;
    let names: Vec<String> = fake.received()[0]
        .tools
        .iter()
        .map(|tool| tool.name.clone())
        .collect();
    assert!(names.is_empty(), "{names:?}");
}

#[tokio::test]
async fn agent_with_tool_sees_description_files() {
    let scenario = Scenario::new("with-tool", &[NAME_TOOL]);
    let (engine, fake) = scenario.engine(vec![response("ok")]);
    scenario.run_turn(&engine).await;
    let request = &fake.received()[0];
    let tool = request
        .tools
        .iter()
        .find(|tool| tool.name == NAME_TOOL)
        .expect("a ferramenta vai no pedido");
    assert!(
        tool.description.contains(&scenario.catalog.to_string()),
        "the description brings the file id: {}",
        tool.description
    );
    assert!(
        tool.description.contains("service catalog"),
        "{}",
        tool.description
    );
    assert!(
        tool.description.contains("modelo de proposta"),
        "{}",
        tool.description
    );
    assert_eq!(
        tool.parameters["properties"]
            .as_object()
            .map(|map| map.keys().cloned().collect::<Vec<_>>()),
        Some(vec!["id".to_owned()])
    );
}

#[tokio::test]
async fn library_empty_tool_is_not_offered_and_turn_still_runs() {
    let scenario = Scenario::new("vazia", &[NAME_TOOL]);
    for file in [scenario.catalog, scenario.proposta] {
        scenario
            .store
            .library()
            .delete(scenario.org, scenario.agent, file)
            .expect("apaga o arquivo");
    }
    let (engine, fake) = scenario.engine(vec![response("ok")]);
    scenario.run_turn(&engine).await;
    let received = fake.received();
    assert!(
        received[0].tools.iter().all(|tool| tool.name != NAME_TOOL),
        "an empty library must not offer the send-file tool: {:?}",
        received[0].tools
    );
}

#[test]
fn attach_library_offers_the_tool_only_with_files() {
    use poph_core::llm::Tool;

    let scenario = Scenario::new("attach", &[NAME_TOOL]);
    let mut offered = vec![Tool {
        name: NAME_TOOL.to_owned(),
        description: "send a file".to_owned(),
        parameters: json!({}),
    }];
    library::attach_library(
        &mut offered,
        &scenario.store,
        scenario.org,
        scenario.agent,
        PromptLocale::En,
    );
    assert_eq!(offered.len(), 1, "same agent with files keeps the tool");
    assert!(
        offered[0].description.contains("service catalog"),
        "{}",
        offered[0].description
    );

    for file in [scenario.catalog, scenario.proposta] {
        scenario
            .store
            .library()
            .delete(scenario.org, scenario.agent, file)
            .expect("deletes the file");
    }
    let mut offered = vec![Tool {
        name: NAME_TOOL.to_owned(),
        description: "send a file".to_owned(),
        parameters: json!({}),
    }];
    library::attach_library(
        &mut offered,
        &scenario.store,
        scenario.org,
        scenario.agent,
        PromptLocale::En,
    );
    assert!(
        offered.is_empty(),
        "an empty library removes the tool from the offered list"
    );
}

#[tokio::test]
async fn argument_beyond_id_refused() {
    let scenario = Scenario::new("arguments", &[NAME_TOOL]);
    let turn = TurnId::generate();
    let error = scenario
        .invoke(
            turn,
            json!({"id": scenario.catalog.to_string(), "caminho": "/etc/passwd"}),
        )
        .await
        .expect_err("path is not accepted");
    assert!(error.contains("does not exist in this tool"), "{error}");
    assert!(scenario.outputs(turn).is_empty());
    assert!(scenario.invoke(turn, json!({"id": "  "})).await.is_err());
}

#[test]
fn file_library_brings_path_relative_blob() {
    let file = LibraryFile {
        id: FileId::generate(),
        org_id: OrgId::generate(),
        agent_id: AgentId::generate(),
        name: "x.pdf".to_owned(),
        description: String::new(),
        mime: "application/pdf".to_owned(),
        size_bytes: 1,
        sha256: "c".repeat(64),
        blob_path: "org/hash".to_owned(),
        created_at: 0,
    };
    assert!(!file.blob_path.starts_with('/'));
}

#[tokio::test]
async fn failure_model_after_file_enqueued_not_repeats_send() {
    let scenario = Scenario::new("falha-arquivo", &[NAME_TOOL]);
    let failure = Script::Failure(LlmError::Unavailable {
        attempts: 3,
        last_error: "503".to_owned(),
    });
    let (engine, fake) = scenario.engine(vec![
        call("c1", json!({"id": scenario.catalog.to_string()})),
        failure,
        response("should not leave"),
    ]);
    let engine = Arc::new(engine);
    let processor = Arc::new(TurnProcessor::new(Arc::clone(&engine)));
    let actors = Actors::new(
        processor.clone(),
        ActorOptions::default(),
        MetricsMemory::own(),
    );
    let flow = Flow::with_metrics(
        Arc::clone(&scenario.store),
        actors,
        FlowOptions::default().with_failure_model(3, Duration::from_millis(50)),
        MetricsFlow::own(),
    );
    processor.attach_io(flow.clone());

    flow.receive_message(
        scenario.org,
        ReceivedMessage {
            integration_id: poph_types::IntegrationId::generate(),
            external_id: "ext-arquivo-falha-1".to_owned(),
            conversation: scenario.conversation,
            text: "send the catalog".to_owned(),
            attachments_json: "[]".to_owned(),
        },
    )
    .expect("records the entry");
    flow.dispatch(scenario.org).expect("despacha");

    for _ in 0..500 {
        let pending = scenario
            .store
            .inbox()
            .count_pending(scenario.org)
            .expect("pendentes");
        let running = scenario
            .store
            .turns()
            .list(
                scenario.org,
                scenario.conversation,
                poph_store::Page::with_limit(10),
            )
            .expect("turnos")
            .iter()
            .any(|turn| turn.state == poph_store::TurnState::Running);
        if pending == 0 && !running {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(150)).await;
    flow.dispatch(scenario.org).expect("dispatches again");
    tokio::time::sleep(Duration::from_millis(100)).await;

    assert_eq!(fake.received().len(), 2, "without repeating the turn");
    let turns = scenario
        .store
        .turns()
        .list(
            scenario.org,
            scenario.conversation,
            poph_store::Page::with_limit(10),
        )
        .expect("turnos");
    assert_eq!(turns.len(), 1, "a single turn");
    let outputs = scenario
        .store
        .outbox()
        .list_pending(scenario.org, 50)
        .expect("output");
    let files = outputs.iter().filter(|item| item.kind == "file").count();
    assert_eq!(files, 1, "the file leaves once");
    assert_eq!(
        scenario
            .store
            .inbox()
            .count_pending(scenario.org)
            .expect("pendentes"),
        0,
        "the entry left the queue (finished with the reason)"
    );
}
