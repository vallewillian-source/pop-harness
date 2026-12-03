use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsMemory, MetricsTurn};
use poph_agent::turn::{FuturePause, NoopObserver, Pause, TurnEngine, TurnOptions};
use poph_agent::{ProductCatalog, ProductSearcher, SearchProduct};
use poph_core::llm::{FakeProvider, FinishReason, LlmEvent, LlmProvider, Script, ToolCall};
use poph_rag::{Embedder, FakeEmbedder, Index, IndexConfig};
use poph_store::{
    NewAgent, NewCategory, NewConversation, NewMessage, NewOrg, NewProduct, Page, Store,
};
use poph_types::{AgentId, ConversationId, OrgId, StructuredInstructions, ToolConfig};

#[derive(Default, Clone)]
struct FakePause;

impl Pause for FakePause {
    fn wait(&self, _duration: Duration) -> FuturePause {
        Box::pin(async {})
    }
}

struct Scenario {
    folder: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    agent: AgentId,
    conversation: ConversationId,
    catalog: Arc<ProductCatalog>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "poph-turno-produto-{label}-{}-{}",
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
            .expect("cria o agente")
            .id;
        let structured = StructuredInstructions {
            tools: vec![ToolConfig {
                name: "buscar_produto".to_owned(),
                enabled: true,
                when_to_use: String::new(),
            }],
            ..StructuredInstructions::default()
        };
        store
            .instructions()
            .save(
                org,
                agent,
                0,
                &structured.to_json(),
                "# Bia\n\nYou are the FixProLar attendant. Never invent a price.",
                true,
            )
            .expect("writes the instructions");
        let category = store
            .categories()
            .create(
                org,
                NewCategory {
                    name: "Pragas urbanas".to_owned(),
                    description: String::new(),
                },
            )
            .expect("cria a categoria")
            .id;
        store
            .products()
            .create(
                org,
                NewProduct {
                    category_id: Some(category),
                    name: "Cockroach disinfestation".to_owned(),
                    aliases: vec!["baratas".to_owned(), "barata".to_owned()],
                    description: "Gel treatment and spraying to eliminate cockroaches.".to_owned(),
                    price_text: "R$ 320,00".to_owned(),
                    price_cents: 32_000,
                    unit: "por visita".to_owned(),
                    conditions: "Payment in up to 3 instalments".to_owned(),
                    ..NewProduct::default()
                },
            )
            .expect("cria o produto");
        let embedder: Arc<dyn Embedder> = Arc::new(FakeEmbedder::new());
        let (index, _) = Index::open(store.rag_path(), embedder, IndexConfig::default())
            .expect("opens the index");
        let catalog = ProductCatalog::new(Arc::clone(&store), Arc::new(index));
        let conversation = store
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
            .id;
        Self {
            folder,
            store,
            org,
            agent,
            conversation,
            catalog,
        }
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
        let catalog: Arc<dyn ProductSearcher> =
            Arc::clone(&self.catalog) as Arc<dyn ProductSearcher>;
        let engine = TurnEngine::new(
            Arc::clone(&self.store),
            config,
            limiter,
            provider,
            TurnOptions::default(),
            MetricsTurn::own(),
        )
        .with_pause(Arc::new(FakePause));
        let registration = SearchProduct::registration(Arc::clone(engine.hot_config()), catalog);
        let engine = engine.with_tools(Arc::new(registration));
        (engine, fake)
    }

    fn say(&self, text: &str) -> poph_types::MessageId {
        self.store
            .messages()
            .write(
                self.org,
                NewMessage {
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

    fn turns(&self) -> Vec<poph_store::Turn> {
        self.store
            .turns()
            .list(self.org, self.conversation, Page::default())
            .expect("lista os turnos")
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

#[tokio::test]
async fn turn_records_product_used_with_price_record() {
    let scenario = Scenario::new("registro");
    scenario
        .catalog
        .synchronise_agent(scenario.org, scenario.agent)
        .await
        .expect("synchronises the index");

    let call = Script::Events(vec![
        LlmEvent::Tool(ToolCall {
            id: "c1".to_owned(),
            nome: "buscar_produto".to_owned(),
            arguments: serde_json::json!({"termo": "baratas"}),
        }),
        LlmEvent::End(FinishReason::ToolCalls),
    ]);
    let (engine, fake) =
        scenario.engine(vec![call, response("The disinfestation costs R$ 320.00.")]);

    let message = scenario.say("how much does the cockroach disinfestation cost?");
    let summary = engine
        .run(
            poph_agent::turn::TurnInput::new(scenario.org, scenario.conversation, message),
            &mut NoopObserver,
        )
        .await
        .expect("o turno roda");
    assert_eq!(summary.state.as_text(), "done");
    assert_eq!(summary.text, "The disinfestation costs R$ 320.00.");

    let requests = fake.received();
    assert_eq!(requests.len(), 2, "one tool round and the closing in text");
    let names: Vec<String> = requests[0]
        .tools
        .iter()
        .map(|tool| tool.nome.clone())
        .collect();
    assert_eq!(names, vec!["buscar_produto".to_owned()]);

    let turns = scenario.turns();
    assert_eq!(turns.len(), 1);
    let registered: serde_json::Value =
        serde_json::from_str(&turns[0].passages_json).expect("JSON do registro");
    let items = registered.as_array().expect("lista");
    let product = items
        .iter()
        .find(|item| item["tipo"] == "produto")
        .expect("the product used is in the record");
    assert_eq!(product["nome"], "Cockroach disinfestation");
    assert_eq!(product["preco_centavos"], 32_000);
    assert_eq!(product["preco_texto"], "R$ 320,00");
    assert_eq!(product["unidade"], "por visita");
}

#[tokio::test]
async fn turn_without_product_keeps_record_empty() {
    let scenario = Scenario::new("vazio");
    let (engine, _) = scenario.engine(vec![response("Hello! How can I help?")]);
    let message = scenario.say("oi");
    engine
        .run(
            poph_agent::turn::TurnInput::new(scenario.org, scenario.conversation, message),
            &mut NoopObserver,
        )
        .await
        .expect("o turno roda");
    let turns = scenario.turns();
    assert_eq!(turns[0].passages_json, "[]");
}
