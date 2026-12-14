use std::path::PathBuf;
use std::sync::Arc;

use poph_agent::base_knowledge::{
    KnowledgeSearcher, QueryKnowledge, SearchFuture, SearchParameters,
};
use poph_agent::cart;
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::library;
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::locales::ToolsText;
use poph_agent::metrics::{MetricsMemory, MetricsTurn};
use poph_agent::products::{
    FutureProducts, ProductParameters, ProductSearcher, SearchProduct, format_products,
};
use poph_agent::turn::{
    DefaultRegistry, InternalTool, MARK_OF_CUTOFF, NoopObserver, ToolContext, ToolFuture,
    ToolRegistry, TurnEngine, TurnInput, TurnOptions, UseTools, offered, register_closing_tool,
    register_flow_tools, register_transfer_tool,
};
use poph_core::llm::{FakeProvider, FinishReason, LlmEvent, LlmProvider, Script, Tool, ToolCall};
use poph_store::{
    AgentChange, NewAgent, NewCategory, NewConversation, NewDepartment, NewLibraryFile, NewOrg,
    NewProduct, Page, Store, Turn,
};
use poph_types::{
    AgentId, ConversationId, FileId, FlowsConfig, MessageId, OrgId, ProductId, PromptLocale,
    StructuredInstructions, ToolConfig, TurnId,
};
use serde_json::{Value, json};

const DEFINITIONS_EN: &str = include_str!("fixtures/locales/tools_definitions_en.json");
const DEFINITIONS_PT_BR: &str = include_str!("fixtures/locales/tools_definitions_pt_br.json");
const DEFINITIONS_ES: &str = include_str!("fixtures/locales/tools_definitions_es.json");
const RESULTS_EN: &str = include_str!("fixtures/locales/tools_results_en.txt");
const RESULTS_PT_BR: &str = include_str!("fixtures/locales/tools_results_pt_br.txt");
const RESULTS_ES: &str = include_str!("fixtures/locales/tools_results_es.txt");

const ENGLISH_WORDS: &[&str] = &[
    "the",
    "you",
    "your",
    "never",
    "when",
    "customer",
    "answer",
    "language",
    "tone",
    "format",
    "scope",
    "available",
    "tools",
];

const AUTHORED_IN_RESULTS: &[&str] =
    &["Cockroach disinfestation", "catalog.pdf", "service catalog"];

struct EmptyKnowledge;

impl KnowledgeSearcher for EmptyKnowledge {
    fn search(
        &self,
        _org: OrgId,
        _agent: AgentId,
        _query: String,
        _parameters: SearchParameters,
    ) -> SearchFuture<'_> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

struct EmptyCatalog;

impl ProductSearcher for EmptyCatalog {
    fn search(
        &self,
        _org: OrgId,
        _agent: AgentId,
        _term: String,
        _category: Option<String>,
        _parameters: ProductParameters,
    ) -> FutureProducts<'_> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

struct Scenario {
    folder: PathBuf,
    store: Arc<Store>,
    config: Arc<ConfigHot>,
    org: OrgId,
    agent: AgentId,
    conversation: ConversationId,
    product: ProductId,
    file: FileId,
}

impl Scenario {
    fn new(label: &str, language: &str) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "poph-locale-tools-{label}-{}-{}",
            std::process::id(),
            AgentId::generate()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("creates the test folder");
        let store = Arc::new(
            Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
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
        let department = store
            .departments()
            .create(
                org,
                NewDepartment {
                    name: "Support".to_owned(),
                    description: String::new(),
                },
            )
            .expect("creates the department")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: format!("Bia {label}"),
                    slug: format!("bia-{label}-{}", AgentId::generate()),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
            .id;
        let current = store.agents().get(org, agent).expect("reads the agent");
        store
            .agents()
            .update(
                org,
                agent,
                current.version,
                AgentChange {
                    handoff_active: Some(true),
                    handoff_department: Some(department),
                    jev_json: Some(
                        serde_json::json!({
                            "handoff_situations": [
                                "customer asks for a person",
                                "legal threat"
                            ]
                        })
                        .to_string(),
                    ),
                    ..AgentChange::default()
                },
            )
            .expect("configures the handoff");
        let mut structured = StructuredInstructions {
            tools: [
                "consultar_base",
                "buscar_produto",
                "enviar_arquivo",
                "transferir",
                "cart_add_item",
                "cart_remove_item",
                "cart_summary",
                "cart_clear",
                "fluxo_executar_acao",
                "fluxo_abandonar",
                "fluxo_iniciar",
                "atendimento_encerrar",
            ]
            .iter()
            .map(|name| ToolConfig {
                name: (*name).to_owned(),
                enabled: true,
                when_to_use: String::new(),
            })
            .collect(),
            ..StructuredInstructions::default()
        };
        structured.tone.language = language.to_owned();
        store
            .instructions()
            .save(
                org,
                agent,
                0,
                &structured.to_json(),
                "# Bia\n\nYou are the store attendant.",
                true,
            )
            .expect("writes the instructions");
        let category = store
            .categories()
            .create(
                org,
                NewCategory {
                    name: "Pragas".to_owned(),
                    description: String::new(),
                },
            )
            .expect("creates the category")
            .id;
        let product = store
            .products()
            .create(
                org,
                NewProduct {
                    category_id: Some(category),
                    name: "Cockroach disinfestation".to_owned(),
                    price_text: String::new(),
                    price_cents: 32_000,
                    unit: "per service".to_owned(),
                    ..NewProduct::default()
                },
            )
            .expect("creates the product")
            .id;
        let file = store
            .library()
            .create(
                org,
                NewLibraryFile {
                    agent_id: agent,
                    name: "catalog.pdf".to_owned(),
                    description: "service catalog".to_owned(),
                    mime: "application/pdf".to_owned(),
                    size_bytes: 4_096,
                    sha256: "b".repeat(64),
                    blob_path: format!("{org}/catalog.pdf"),
                },
            )
            .expect("creates the file")
            .id;
        let conversation = Self::open_conversation(&store, org, agent);
        let config = Arc::new(ConfigHot::new(
            Arc::clone(&store),
            HotConfigOptions::default(),
            MetricsMemory::own(),
        ));
        Self {
            folder,
            store,
            config,
            org,
            agent,
            conversation,
            product,
            file,
        }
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
            .expect("opens the conversation")
            .id
    }

    fn registry(&self) -> DefaultRegistry {
        let registration = QueryKnowledge::registration(
            Arc::clone(&self.config),
            Arc::new(EmptyKnowledge) as Arc<dyn KnowledgeSearcher>,
        );
        let registration = registration.with(SearchProduct::new_as_tool(
            Arc::clone(&self.config),
            Arc::new(EmptyCatalog) as Arc<dyn ProductSearcher>,
        ));
        let registration = cart::register(registration, Arc::clone(&self.store));
        let registration = library::register(registration, Arc::clone(&self.store));
        let registration = register_transfer_tool(registration, Arc::clone(&self.store));
        let registration = register_flow_tools(
            registration,
            Arc::clone(&self.store),
            &FlowsConfig::default(),
        );
        register_closing_tool(registration, Arc::clone(&self.store))
    }

    fn context(
        &self,
        locale: PromptLocale,
        conversation: ConversationId,
        turn: TurnId,
    ) -> ToolContext {
        ToolContext {
            org: self.org,
            conversation,
            agent: self.agent,
            turn,
            locale,
            usage: UseTools::new(),
        }
    }

    async fn run(
        &self,
        locale: PromptLocale,
        conversation: ConversationId,
        turn: TurnId,
        name: &str,
        arguments: Value,
    ) -> Result<String, String> {
        let registration = self.registry();
        let tool = registration.tool(name).expect("the tool is registered");
        tool.run(self.context(locale, conversation, turn), arguments)
            .await
    }

    fn definitions(&self, locale: PromptLocale) -> String {
        definitions_of(&self.registry(), locale)
    }

    async fn results(&self, locale: PromptLocale) -> Vec<(String, String)> {
        let mut output: Vec<(String, String)> = Vec::new();
        let turn = TurnId::generate();
        let mut push = |name: &str, text: String| {
            output.push((
                name.to_owned(),
                text.replace(&self.product.to_string(), "{product}")
                    .replace(&self.file.to_string(), "{file}"),
            ));
        };
        push(
            "knowledge_empty",
            self.run(
                locale,
                self.conversation,
                turn,
                "consultar_base",
                json!({"consulta": "prazo"}),
            )
            .await
            .expect("the knowledge tool runs"),
        );
        push("product_not_found", format_products(&[], locale));
        push(
            "cart_add",
            self.run(
                locale,
                self.conversation,
                turn,
                "cart_add_item",
                json!({"produto_id": self.product.to_string(), "quantidade": 2}),
            )
            .await
            .expect("the cart add runs"),
        );
        push(
            "cart_summary",
            self.run(locale, self.conversation, turn, "cart_summary", json!({}))
                .await
                .expect("the cart summary runs"),
        );
        push(
            "cart_remove",
            self.run(
                locale,
                self.conversation,
                turn,
                "cart_remove_item",
                json!({"produto_id": self.product.to_string(), "quantidade": 1}),
            )
            .await
            .expect("the cart remove runs"),
        );
        push(
            "cart_price_refusal",
            self.run(
                locale,
                self.conversation,
                turn,
                "cart_add_item",
                json!({
                    "produto_id": self.product.to_string(),
                    "quantidade": 1,
                    "price_cents": 1
                }),
            )
            .await
            .expect_err("the price field is refused"),
        );
        push(
            "cart_unknown_key",
            self.run(
                locale,
                self.conversation,
                turn,
                "cart_add_item",
                json!({"produto_id": self.product.to_string(), "caminho": "x"}),
            )
            .await
            .expect_err("the unknown field is refused"),
        );
        push(
            "cart_quantity_invalid",
            self.run(
                locale,
                self.conversation,
                turn,
                "cart_add_item",
                json!({"produto_id": self.product.to_string(), "quantidade": 0}),
            )
            .await
            .expect_err("the quantity is refused"),
        );
        push(
            "cart_clean",
            self.run(locale, self.conversation, turn, "cart_clear", json!({}))
                .await
                .expect("the cart clean runs"),
        );
        push(
            "cart_summary_empty",
            self.run(locale, self.conversation, turn, "cart_summary", json!({}))
                .await
                .expect("the empty summary runs"),
        );
        push(
            "file_queued",
            self.run(
                locale,
                self.conversation,
                turn,
                "enviar_arquivo",
                json!({"id": self.file.to_string()}),
            )
            .await
            .expect("the file enqueues"),
        );
        push(
            "file_already_queued",
            self.run(
                locale,
                self.conversation,
                turn,
                "enviar_arquivo",
                json!({"id": self.file.to_string()}),
            )
            .await
            .expect("the repeated file enqueues nothing"),
        );
        push(
            "file_missing",
            self.run(
                locale,
                self.conversation,
                turn,
                "enviar_arquivo",
                json!({"id": FileId::generate().to_string()}),
            )
            .await
            .expect_err("the missing file is refused"),
        );
        let mut offered_tools = vec![Tool {
            name: "enviar_arquivo".to_owned(),
            description: "base".to_owned(),
            parameters: json!({"type": "object"}),
        }];
        library::attach_library(
            &mut offered_tools,
            &self.store,
            self.org,
            self.agent,
            locale,
        );
        push("library_listing", offered_tools[0].description.clone());
        let transferred = self
            .run(
                locale,
                self.conversation,
                turn,
                "transferir",
                json!({"reason": "customer asked"}),
            )
            .await
            .expect("the transfer runs");
        push("transfer_done", transferred);
        let again = self
            .run(
                locale,
                self.conversation,
                turn,
                "transferir",
                json!({"reason": "again"}),
            )
            .await
            .expect("the repeated transfer is idempotent");
        push("transfer_already", again);
        let closed = Self::open_conversation(&self.store, self.org, self.agent);
        let current = self
            .store
            .conversations()
            .get(self.org, closed)
            .expect("reads the closed conversation");
        self.store
            .conversations()
            .close_audited(self.org, closed, current.version, "test".to_owned())
            .expect("closes the conversation");
        push(
            "transfer_closed",
            self.run(
                locale,
                closed,
                turn,
                "transferir",
                json!({"reason": "closed"}),
            )
            .await
            .expect_err("the closed conversation is refused"),
        );
        let current = self
            .store
            .agents()
            .get(self.org, self.agent)
            .expect("reads the agent");
        self.store
            .agents()
            .update(
                self.org,
                self.agent,
                current.version,
                AgentChange {
                    handoff_active: Some(false),
                    ..AgentChange::default()
                },
            )
            .expect("disables the handoff");
        let disabled = Self::open_conversation(&self.store, self.org, self.agent);
        push(
            "transfer_disabled",
            self.run(locale, disabled, turn, "transferir", json!({}))
                .await
                .expect_err("the disabled handoff is refused"),
        );
        output
    }

    async fn run_engine(
        &self,
        registration: DefaultRegistry,
        scripts: Vec<Script>,
        text: &str,
    ) -> Turn {
        let provider = Arc::new(FakeProvider::with_scripts(scripts));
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
            provider as Arc<dyn LlmProvider>,
            TurnOptions::default(),
            MetricsTurn::own(),
        )
        .with_tools(Arc::new(registration));
        let message = self.say(text);
        engine
            .run(
                TurnInput::new(self.org, self.conversation, message),
                &mut NoopObserver,
            )
            .await
            .expect("the turn runs");
        let turns = self
            .store
            .turns()
            .list(self.org, self.conversation, Page::default())
            .expect("lists the turns");
        turns.into_iter().last().expect("there is a recorded turn")
    }

    fn say(&self, text: &str) -> MessageId {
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
            .expect("writes the message")
            .id
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

struct ErrorTool;

impl InternalTool for ErrorTool {
    fn name(&self) -> &'static str {
        "consultar_base"
    }

    fn description(&self) -> &'static str {
        "test tool"
    }

    fn parameters(&self) -> Value {
        json!({"type": "object"})
    }

    fn run(&self, context: ToolContext, arguments: Value) -> ToolFuture {
        Box::pin(async move {
            let text = ToolsText::of(context.locale);
            let kind = arguments
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let template = match kind {
                "argument_required" => text.query_required,
                "invalid_id" => text.cart_product_invalid,
                "unknown_code" => text.cart_unknown_key,
                "unknown_field" => text.file_unknown_key,
                "reason_text" => text.transfer_reason_not_text,
                "flow_argument" => text.flow_argument_required,
                "flow_fields" => text.flow_fields_object,
                "config" => text.config_load_error,
                "price" => text.cart_price_refusal,
                "quantity" => text.cart_quantity_invalid,
                "unavailable" => text.cart_unavailable_product,
                "file_missing" => text.file_missing,
                "transfer_disabled" => text.transfer_disabled,
                "flow_case" => text.flow_case_missing,
                other => panic!("unknown error kind `{other}`"),
            };
            Err(template.replace("{}", "x"))
        })
    }
}

fn definitions_of(registration: &DefaultRegistry, locale: PromptLocale) -> String {
    let mut output = serde_json::Map::new();
    for name in registration.names() {
        let tool = registration.tool(&name).expect("the tool is registered");
        let definition = tool.definition(locale);
        output.insert(
            name,
            json!({
                "name": definition.name,
                "description": definition.description,
                "parameters": definition.parameters,
            }),
        );
    }
    serde_json::to_string_pretty(&Value::Object(output)).expect("the definitions serialize")
}

fn results_text(results: &[(String, String)]) -> String {
    let mut text = String::new();
    for (name, value) in results {
        text.push_str(&format!("== {name} ==\n{value}\n"));
    }
    text
}

fn strip_descriptions(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.remove("description");
            for child in map.values_mut() {
                strip_descriptions(child);
            }
        }
        Value::Array(items) => {
            for item in items {
                strip_descriptions(item);
            }
        }
        _ => {}
    }
}

fn collect_descriptions(value: &Value, output: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            if let Some(description) = map.get("description").and_then(Value::as_str) {
                output.push(description.to_owned());
            }
            for child in map.values() {
                collect_descriptions(child, output);
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_descriptions(item, output);
            }
        }
        _ => {}
    }
}

fn without_backticks(text: &str) -> String {
    let mut output = String::new();
    let mut inside = false;
    for character in text.chars() {
        if character == '`' {
            inside = !inside;
            continue;
        }
        if !inside {
            output.push(character);
        }
    }
    output
}

fn english_words_in(text: &str) -> Vec<String> {
    let cleaned = without_backticks(text).to_lowercase();
    let tokens: Vec<String> = cleaned
        .split(|character: char| !character.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_owned)
        .collect();
    let mut found: Vec<String> = tokens
        .iter()
        .filter(|token| ENGLISH_WORDS.contains(&token.as_str()))
        .cloned()
        .collect();
    for pair in tokens.windows(2) {
        if pair[0] == "do" && pair[1] == "not" {
            found.push("do not".to_owned());
        }
    }
    found
}

fn assert_no_english(text: &str, label: &str) {
    let found = english_words_in(text);
    assert!(
        found.is_empty(),
        "English prose in `{label}`: {found:?}\n{text}"
    );
}

struct CatalogueEntry {
    en: &'static str,
    pt: &'static str,
    es: &'static str,
}

fn entry(en: &'static str, pt: &'static str, es: &'static str) -> CatalogueEntry {
    CatalogueEntry { en, pt, es }
}

fn catalogue() -> Vec<CatalogueEntry> {
    let en = ToolsText::of(PromptLocale::En);
    let pt = ToolsText::of(PromptLocale::PtBr);
    let es = ToolsText::of(PromptLocale::Es);
    vec![
        entry(
            en.arguments_object,
            pt.arguments_object,
            es.arguments_object,
        ),
        entry(
            en.query_knowledge_description,
            pt.query_knowledge_description,
            es.query_knowledge_description,
        ),
        entry(
            en.query_knowledge_parameter_terms,
            pt.query_knowledge_parameter_terms,
            es.query_knowledge_parameter_terms,
        ),
        entry(en.query_required, pt.query_required, es.query_required),
        entry(
            en.config_load_error,
            pt.config_load_error,
            es.config_load_error,
        ),
        entry(
            en.knowledge_search_error,
            pt.knowledge_search_error,
            es.knowledge_search_error,
        ),
        entry(en.knowledge_empty, pt.knowledge_empty, es.knowledge_empty),
        entry(
            en.search_product_description,
            pt.search_product_description,
            es.search_product_description,
        ),
        entry(
            en.search_product_parameter_term,
            pt.search_product_parameter_term,
            es.search_product_parameter_term,
        ),
        entry(
            en.search_product_parameter_category,
            pt.search_product_parameter_category,
            es.search_product_parameter_category,
        ),
        entry(
            en.search_product_parameter_limit,
            pt.search_product_parameter_limit,
            es.search_product_parameter_limit,
        ),
        entry(
            en.product_required,
            pt.product_required,
            es.product_required,
        ),
        entry(
            en.product_search_error,
            pt.product_search_error,
            es.product_search_error,
        ),
        entry(
            en.product_not_found,
            pt.product_not_found,
            es.product_not_found,
        ),
        entry(
            en.cart_add_description,
            pt.cart_add_description,
            es.cart_add_description,
        ),
        entry(
            en.cart_remove_description,
            pt.cart_remove_description,
            es.cart_remove_description,
        ),
        entry(
            en.cart_summary_description,
            pt.cart_summary_description,
            es.cart_summary_description,
        ),
        entry(
            en.cart_clear_description,
            pt.cart_clear_description,
            es.cart_clear_description,
        ),
        entry(
            en.cart_parameter_product_id,
            pt.cart_parameter_product_id,
            es.cart_parameter_product_id,
        ),
        entry(
            en.cart_parameter_quantity_add,
            pt.cart_parameter_quantity_add,
            es.cart_parameter_quantity_add,
        ),
        entry(
            en.cart_parameter_quantity_remove,
            pt.cart_parameter_quantity_remove,
            es.cart_parameter_quantity_remove,
        ),
        entry(
            en.cart_price_refusal,
            pt.cart_price_refusal,
            es.cart_price_refusal,
        ),
        entry(
            en.cart_unknown_key,
            pt.cart_unknown_key,
            es.cart_unknown_key,
        ),
        entry(
            en.cart_product_required,
            pt.cart_product_required,
            es.cart_product_required,
        ),
        entry(
            en.cart_product_invalid,
            pt.cart_product_invalid,
            es.cart_product_invalid,
        ),
        entry(
            en.cart_quantity_invalid,
            pt.cart_quantity_invalid,
            es.cart_quantity_invalid,
        ),
        entry(
            en.cart_added_named,
            pt.cart_added_named,
            es.cart_added_named,
        ),
        entry(en.cart_added, pt.cart_added, es.cart_added),
        entry(
            en.cart_removed_named,
            pt.cart_removed_named,
            es.cart_removed_named,
        ),
        entry(en.cart_removed, pt.cart_removed, es.cart_removed),
        entry(
            en.cart_summary_header,
            pt.cart_summary_header,
            es.cart_summary_header,
        ),
        entry(en.cart_cleaned, pt.cart_cleaned, es.cart_cleaned),
        entry(en.cart_empty, pt.cart_empty, es.cart_empty),
        entry(en.cart_header, pt.cart_header, es.cart_header),
        entry(en.cart_line, pt.cart_line, es.cart_line),
        entry(en.cart_total, pt.cart_total, es.cart_total),
        entry(en.cart_no_id, pt.cart_no_id, es.cart_no_id),
        entry(
            en.cart_unavailable_product,
            pt.cart_unavailable_product,
            es.cart_unavailable_product,
        ),
        entry(
            en.cart_product_not_in_cart,
            pt.cart_product_not_in_cart,
            es.cart_product_not_in_cart,
        ),
        entry(
            en.cart_conversation_not_found,
            pt.cart_conversation_not_found,
            es.cart_conversation_not_found,
        ),
        entry(
            en.cart_update_failure,
            pt.cart_update_failure,
            es.cart_update_failure,
        ),
        entry(en.cart_limit_add, pt.cart_limit_add, es.cart_limit_add),
        entry(
            en.cart_limit_total,
            pt.cart_limit_total,
            es.cart_limit_total,
        ),
        entry(
            en.send_file_description,
            pt.send_file_description,
            es.send_file_description,
        ),
        entry(
            en.send_file_parameter_id,
            pt.send_file_parameter_id,
            es.send_file_parameter_id,
        ),
        entry(
            en.file_unknown_key,
            pt.file_unknown_key,
            es.file_unknown_key,
        ),
        entry(
            en.file_id_required,
            pt.file_id_required,
            es.file_id_required,
        ),
        entry(en.file_id_invalid, pt.file_id_invalid, es.file_id_invalid),
        entry(en.file_missing, pt.file_missing, es.file_missing),
        entry(
            en.file_prepare_failure,
            pt.file_prepare_failure,
            es.file_prepare_failure,
        ),
        entry(en.file_queued, pt.file_queued, es.file_queued),
        entry(
            en.file_already_queued,
            pt.file_already_queued,
            es.file_already_queued,
        ),
        entry(en.file_result, pt.file_result, es.file_result),
        entry(
            en.library_listing_header,
            pt.library_listing_header,
            es.library_listing_header,
        ),
        entry(en.library_showing, pt.library_showing, es.library_showing),
        entry(
            en.transfer_description,
            pt.transfer_description,
            es.transfer_description,
        ),
        entry(
            en.transfer_parameter_reason,
            pt.transfer_parameter_reason,
            es.transfer_parameter_reason,
        ),
        entry(
            en.transfer_situations,
            pt.transfer_situations,
            es.transfer_situations,
        ),
        entry(
            en.transfer_agent_read_error,
            pt.transfer_agent_read_error,
            es.transfer_agent_read_error,
        ),
        entry(
            en.transfer_disabled,
            pt.transfer_disabled,
            es.transfer_disabled,
        ),
        entry(
            en.transfer_no_destination,
            pt.transfer_no_destination,
            es.transfer_no_destination,
        ),
        entry(
            en.transfer_conversation_read_error,
            pt.transfer_conversation_read_error,
            es.transfer_conversation_read_error,
        ),
        entry(en.transfer_closed, pt.transfer_closed, es.transfer_closed),
        entry(
            en.transfer_already,
            pt.transfer_already,
            es.transfer_already,
        ),
        entry(en.transfer_done, pt.transfer_done, es.transfer_done),
        entry(
            en.transfer_failure,
            pt.transfer_failure,
            es.transfer_failure,
        ),
        entry(
            en.transfer_reason_not_text,
            pt.transfer_reason_not_text,
            es.transfer_reason_not_text,
        ),
        entry(
            en.flow_action_description,
            pt.flow_action_description,
            es.flow_action_description,
        ),
        entry(
            en.flow_action_parameter_action,
            pt.flow_action_parameter_action,
            es.flow_action_parameter_action,
        ),
        entry(
            en.flow_action_parameter_fields,
            pt.flow_action_parameter_fields,
            es.flow_action_parameter_fields,
        ),
        entry(
            en.flow_action_parameter_key,
            pt.flow_action_parameter_key,
            es.flow_action_parameter_key,
        ),
        entry(
            en.flow_abandon_description,
            pt.flow_abandon_description,
            es.flow_abandon_description,
        ),
        entry(
            en.flow_abandon_parameter_reason,
            pt.flow_abandon_parameter_reason,
            es.flow_abandon_parameter_reason,
        ),
        entry(
            en.flow_abandon_parameter_key,
            pt.flow_abandon_parameter_key,
            es.flow_abandon_parameter_key,
        ),
        entry(
            en.flow_start_description,
            pt.flow_start_description,
            es.flow_start_description,
        ),
        entry(
            en.flow_start_parameter_id,
            pt.flow_start_parameter_id,
            es.flow_start_parameter_id,
        ),
        entry(
            en.close_service_description,
            pt.close_service_description,
            es.close_service_description,
        ),
        entry(
            en.flow_argument_required,
            pt.flow_argument_required,
            es.flow_argument_required,
        ),
        entry(
            en.flow_fields_object,
            pt.flow_fields_object,
            es.flow_fields_object,
        ),
        entry(
            en.flow_key_not_text,
            pt.flow_key_not_text,
            es.flow_key_not_text,
        ),
        entry(
            en.flow_case_missing,
            pt.flow_case_missing,
            es.flow_case_missing,
        ),
        entry(
            en.flow_service_closed,
            pt.flow_service_closed,
            es.flow_service_closed,
        ),
        entry(
            en.flow_none_in_progress,
            pt.flow_none_in_progress,
            es.flow_none_in_progress,
        ),
        entry(
            en.flow_already_active,
            pt.flow_already_active,
            es.flow_already_active,
        ),
        entry(
            en.flow_already_recorded,
            pt.flow_already_recorded,
            es.flow_already_recorded,
        ),
        entry(
            en.flow_abandoned_result,
            pt.flow_abandoned_result,
            es.flow_abandoned_result,
        ),
        entry(
            en.flow_abandoned_already,
            pt.flow_abandoned_already,
            es.flow_abandoned_already,
        ),
        entry(
            en.flow_read_failure,
            pt.flow_read_failure,
            es.flow_read_failure,
        ),
        entry(
            en.flow_read_action_key,
            pt.flow_read_action_key,
            es.flow_read_action_key,
        ),
        entry(en.flow_read_case, pt.flow_read_case, es.flow_read_case),
        entry(
            en.flow_read_execution,
            pt.flow_read_execution,
            es.flow_read_execution,
        ),
        entry(
            en.flow_read_abandon_key,
            pt.flow_read_abandon_key,
            es.flow_read_abandon_key,
        ),
        entry(
            en.flow_read_released,
            pt.flow_read_released,
            es.flow_read_released,
        ),
        entry(
            en.flow_read_opening,
            pt.flow_read_opening,
            es.flow_read_opening,
        ),
        entry(en.flow_read_write, pt.flow_read_write, es.flow_read_write),
        entry(
            en.flow_could_not_read,
            pt.flow_could_not_read,
            es.flow_could_not_read,
        ),
        entry(en.flow_conflict, pt.flow_conflict, es.flow_conflict),
        entry(
            en.flow_effect_note,
            pt.flow_effect_note,
            es.flow_effect_note,
        ),
        entry(
            en.flow_not_released,
            pt.flow_not_released,
            es.flow_not_released,
        ),
        entry(en.flow_started, pt.flow_started, es.flow_started),
        entry(
            en.flow_started_no_step,
            pt.flow_started_no_step,
            es.flow_started_no_step,
        ),
        entry(
            en.flow_step_missing,
            pt.flow_step_missing,
            es.flow_step_missing,
        ),
        entry(
            en.flow_current_step,
            pt.flow_current_step,
            es.flow_current_step,
        ),
        entry(
            en.flow_step_guidance,
            pt.flow_step_guidance,
            es.flow_step_guidance,
        ),
        entry(
            en.flow_required_fields,
            pt.flow_required_fields,
            es.flow_required_fields,
        ),
        entry(
            en.flow_still_to_act,
            pt.flow_still_to_act,
            es.flow_still_to_act,
        ),
        entry(
            en.flow_valid_actions,
            pt.flow_valid_actions,
            es.flow_valid_actions,
        ),
        entry(en.flow_decision, pt.flow_decision, es.flow_decision),
        entry(
            en.flow_end_with_result,
            pt.flow_end_with_result,
            es.flow_end_with_result,
        ),
        entry(en.flow_end, pt.flow_end, es.flow_end),
        entry(
            en.flow_no_more_action,
            pt.flow_no_more_action,
            es.flow_no_more_action,
        ),
        entry(en.flow_none, pt.flow_none, es.flow_none),
        entry(
            en.flow_actions_none,
            pt.flow_actions_none,
            es.flow_actions_none,
        ),
        entry(
            en.flow_moved_forward,
            pt.flow_moved_forward,
            es.flow_moved_forward,
        ),
        entry(en.flow_same_step, pt.flow_same_step, es.flow_same_step),
        entry(
            en.flow_reached_outcome,
            pt.flow_reached_outcome,
            es.flow_reached_outcome,
        ),
        entry(
            en.close_service_done,
            pt.close_service_done,
            es.close_service_done,
        ),
        entry(
            en.close_service_already,
            pt.close_service_already,
            es.close_service_already,
        ),
        entry(
            en.close_service_failure,
            pt.close_service_failure,
            es.close_service_failure,
        ),
    ]
}

#[tokio::test]
async fn every_locale_offers_the_same_contract() {
    let scenario = Scenario::new("contract", "en");
    let registration = scenario.registry();
    let names = registration.names();
    assert_eq!(names.len(), 12, "the engine tools are all registered");
    let mut en_definitions = Value::Object(Default::default());
    for locale in [PromptLocale::En, PromptLocale::PtBr, PromptLocale::Es] {
        let definitions: Value =
            serde_json::from_str(&scenario.definitions(locale)).expect("definitions JSON");
        let offered_tools = offered(&registration, &names, locale);
        assert_eq!(
            offered_tools.len(),
            names.len(),
            "every enabled engine tool is offered"
        );
        let mut offered_names: Vec<String> =
            offered_tools.iter().map(|tool| tool.name.clone()).collect();
        offered_names.sort();
        assert_eq!(
            offered_names, names,
            "the offered names are the enabled ones"
        );
        let mut structural = definitions.clone();
        strip_descriptions(&mut structural);
        if locale == PromptLocale::En {
            en_definitions = structural;
        } else {
            assert_eq!(
                structural, en_definitions,
                "names, schema keys, enums and required are identical in {locale:?}"
            );
        }
    }
    let english: Value =
        serde_json::from_str(DEFINITIONS_EN).expect("the English golden fixture is JSON");
    let portuguese: Value =
        serde_json::from_str(DEFINITIONS_PT_BR).expect("the Portuguese golden fixture is JSON");
    let spanish: Value =
        serde_json::from_str(DEFINITIONS_ES).expect("the Spanish golden fixture is JSON");
    for (locale, golden) in [
        (PromptLocale::En, english),
        (PromptLocale::PtBr, portuguese),
        (PromptLocale::Es, spanish),
    ] {
        let current: Value =
            serde_json::from_str(&scenario.definitions(locale)).expect("definitions JSON");
        assert_eq!(
            current, golden,
            "the {locale:?} definitions match the golden fixture"
        );
    }
}

#[tokio::test]
async fn portuguese_definitions_have_no_english() {
    let scenario = Scenario::new("definicoes-pt", "pt-BR");
    let definitions: Value =
        serde_json::from_str(&scenario.definitions(PromptLocale::PtBr)).expect("definitions JSON");
    let english: Value =
        serde_json::from_str(&scenario.definitions(PromptLocale::En)).expect("definitions JSON");
    let mut descriptions = Vec::new();
    collect_descriptions(&definitions, &mut descriptions);
    assert_eq!(
        descriptions.len(),
        28,
        "every engine description and parameter description is localized"
    );
    for description in &descriptions {
        assert_no_english(description, "pt-BR definition");
    }
    let english = english["buscar_produto"]["parameters"]["properties"]["termo"]["description"]
        .as_str()
        .expect("english description");
    let portuguese =
        definitions["buscar_produto"]["parameters"]["properties"]["termo"]["description"]
            .as_str()
            .expect("portuguese description");
    assert_ne!(english, portuguese);
    for (tool, tokens) in [
        ("consultar_base", vec!["consulta"]),
        ("buscar_produto", vec!["termo", "categoria", "limite"]),
        (
            "cart_add_item",
            vec!["buscar_produto", "produto_id", "quantidade"],
        ),
        (
            "cart_remove_item",
            vec!["buscar_produto", "produto_id", "quantidade"],
        ),
        ("enviar_arquivo", vec!["id"]),
        (
            "fluxo_executar_acao",
            vec![
                "<fluxo_em_andamento>",
                "idempotency_key",
                "fields",
                "action",
            ],
        ),
        ("fluxo_iniciar", vec!["<fluxos_de_atendimento>", "flow_id"]),
        ("fluxo_abandonar", vec!["idempotency_key", "reason"]),
    ] {
        let description = definitions[tool]["description"]
            .as_str()
            .expect("tool description");
        let parameters = definitions[tool]["parameters"].to_string();
        for token in tokens {
            assert!(
                description.contains(token) || parameters.contains(token),
                "`{token}` stays in {tool}: {description} {parameters}"
            );
        }
    }
}

#[tokio::test]
async fn spanish_definitions_are_complete_and_not_a_fallback() {
    let scenario = Scenario::new("definicoes-es", "es");
    let spanish: Value =
        serde_json::from_str(&scenario.definitions(PromptLocale::Es)).expect("definitions JSON");
    let english: Value =
        serde_json::from_str(&scenario.definitions(PromptLocale::En)).expect("definitions JSON");
    let mut spanish_descriptions = Vec::new();
    collect_descriptions(&spanish, &mut spanish_descriptions);
    let mut english_descriptions = Vec::new();
    collect_descriptions(&english, &mut english_descriptions);
    assert_eq!(spanish_descriptions.len(), english_descriptions.len());
    for (spanish_text, english_text) in spanish_descriptions.iter().zip(&english_descriptions) {
        assert!(!spanish_text.is_empty());
        assert_ne!(
            spanish_text, english_text,
            "Spanish must not fall back to English"
        );
    }
}

#[tokio::test]
async fn catalogues_are_complete_in_every_locale() {
    const CART_TOTAL: &str = "Total: {}\n</carrinho_orcamento>";
    let en = ToolsText::of(PromptLocale::En);
    for (index, catalogue_entry) in catalogue().into_iter().enumerate() {
        let label = format!("field {index}");
        assert!(!catalogue_entry.pt.is_empty(), "{label}");
        assert!(!catalogue_entry.es.is_empty(), "{label}");
        if catalogue_entry.pt == catalogue_entry.en {
            assert_eq!(
                catalogue_entry.en, CART_TOTAL,
                "Portuguese falls back to English in {label}"
            );
        }
        if catalogue_entry.es == catalogue_entry.en {
            assert_eq!(
                catalogue_entry.en, CART_TOTAL,
                "Spanish falls back to English in {label}"
            );
        }
    }
    assert_eq!(en.argument_markers, &["argument", "is not a valid"]);
}

#[tokio::test]
async fn english_results_are_byte_identical_to_the_base() {
    let scenario = Scenario::new("results-en", "en");
    let results = scenario.results(PromptLocale::En).await;
    assert_eq!(results_text(&results), RESULTS_EN);
    assert_eq!(MARK_OF_CUTOFF, "…[truncated]");
}

#[tokio::test]
async fn results_and_errors_follow_the_locale() {
    let scenario = Scenario::new("results-pt", "pt-BR");
    let portuguese = scenario.results(PromptLocale::PtBr).await;
    let portuguese_text = results_text(&portuguese);
    assert_eq!(portuguese_text, RESULTS_PT_BR);
    for (name, value) in &portuguese {
        if name.ends_with("_refusal")
            || name.ends_with("_invalid")
            || name.ends_with("_missing")
            || name == "cart_unknown_key"
        {
            assert!(value.starts_with("error: "), "`error:` in {name}: {value}");
        }
        let clean = AUTHORED_IN_RESULTS
            .iter()
            .fold(value.clone(), |text, authored| text.replace(authored, ""));
        assert_no_english(&clean, name);
    }
    let spanish_scenario = Scenario::new("results-es", "es");
    let spanish = spanish_scenario.results(PromptLocale::Es).await;
    assert_eq!(results_text(&spanish), RESULTS_ES);
}

#[tokio::test]
async fn tool_error_reason_table_is_identical_in_the_three_locales() {
    let cases: &[(&str, &str)] = &[
        ("argument_required", "argument_invalid"),
        ("invalid_id", "argument_invalid"),
        ("unknown_code", "argument_invalid"),
        ("unknown_field", "argument_invalid"),
        ("reason_text", "argument_invalid"),
        ("flow_argument", "argument_invalid"),
        ("flow_fields", "argument_invalid"),
        ("config", "execution_error"),
        ("price", "execution_error"),
        ("quantity", "execution_error"),
        ("unavailable", "execution_error"),
        ("file_missing", "execution_error"),
        ("transfer_disabled", "execution_error"),
        ("flow_case", "execution_error"),
    ];
    for (label, language, locale) in [
        ("table-en", "en", PromptLocale::En),
        ("table-pt", "pt-BR", PromptLocale::PtBr),
        ("table-es", "es", PromptLocale::Es),
    ] {
        let scenario = Scenario::new(label, language);
        for chunk in cases.chunks(7) {
            let scripts = vec![
                Script::Events(
                    chunk
                        .iter()
                        .enumerate()
                        .map(|(index, (kind, _))| {
                            LlmEvent::Tool(ToolCall {
                                id: format!("call-{index}"),
                                name: "consultar_base".to_owned(),
                                arguments: json!({"kind": kind}),
                            })
                        })
                        .chain(std::iter::once(LlmEvent::End(FinishReason::ToolCalls)))
                        .collect(),
                ),
                Script::Events(vec![
                    LlmEvent::Text("ok".to_owned()),
                    LlmEvent::End(FinishReason::Completed),
                ]),
            ];
            let registration = DefaultRegistry::new().with(Arc::new(ErrorTool));
            let turn = scenario
                .run_engine(registration, scripts, "what is the deadline?")
                .await;
            let record: Value = serde_json::from_str(&turn.tools_json).expect("tools_json is JSON");
            let calls = record["calls"].as_array().expect("calls array");
            assert_eq!(calls.len(), chunk.len(), "one recorded call per error");
            for (call, (kind, expected_reason)) in calls.iter().zip(chunk) {
                assert_eq!(
                    call["reason"], *expected_reason,
                    "kind `{kind}` in {language}"
                );
                let result = call["result"].as_str().expect("result text");
                assert!(
                    result.starts_with("error: "),
                    "the error prefix stays in {language}: {result}"
                );
                if locale != PromptLocale::En {
                    let clean = AUTHORED_IN_RESULTS
                        .iter()
                        .fold(result.to_owned(), |text, authored| {
                            text.replace(authored, "")
                        });
                    assert_no_english(&clean, &format!("{language} error `{kind}`"));
                }
            }
        }
    }
}

#[tokio::test]
async fn product_and_knowledge_empty_results_are_portuguese() {
    let scenario = Scenario::new("vazios", "pt-BR");
    let portuguese = ToolsText::of(PromptLocale::PtBr);
    let products = format_products(&[], PromptLocale::PtBr);
    assert_eq!(products, portuguese.product_not_found);
    assert_no_english(&products, "product not found");
    let knowledge = scenario
        .run(
            PromptLocale::PtBr,
            scenario.conversation,
            TurnId::generate(),
            "consultar_base",
            json!({"consulta": "prazo"}),
        )
        .await
        .expect("the knowledge tool runs");
    assert_eq!(knowledge, portuguese.knowledge_empty);
    assert_no_english(&knowledge, "knowledge empty");
}
