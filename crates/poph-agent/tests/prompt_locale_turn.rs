use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use futures::stream;
use poph_agent::AgentError;
use poph_agent::base_knowledge::{
    KnowledgeSearcher, QueryKnowledge, RecoveredPassage, SearchFuture, SearchParameters,
};
use poph_agent::cart;
use poph_agent::composer::compose_secure_instructions;
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::library;
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::locales::{ComposerText, ContextText, RuntimeText, ToolsText};
use poph_agent::metrics::{MetricsMemory, MetricsTurn};
use poph_agent::products::{
    FoundProduct, FutureProducts, ProductParameters, ProductSearcher, SearchProduct,
};
use poph_agent::summary::{Summary, SummaryOptions};
use poph_agent::turn::{
    ABRE_FLOWS, DefaultRegistry, NoopObserver, SiteRun, ToolRegistry, TurnEngine, TurnInput,
    TurnOptions, TurnSummary, register_closing_tool, register_flow_tools, register_transfer_tool,
};
use poph_core::llm::{
    Cancellation, FinishReason, LlmError, LlmEvent, LlmProvider, LlmStream, Message as LlmMessage,
    Part, Request, Script, ToolCall, Usage, validate_request,
};
use poph_flows::Limits as FlowLimits;
use poph_flows::compile;
use poph_flows::locales::FlowsText;
use poph_flows::prompt::BLOCK_CAP;
use poph_jev::guards::COMMITMENT_UNDUE;
use poph_jev::{
    BatchResponse, FakeJev, G6_APPROVED, G6_REVIEW_PRICE, GateEvaluator, GuardId, IdGate,
    JevEngine, JevRequest, JevResponse,
};
use poph_store::{
    AgentChange, Direction, NewAgent, NewConversation, NewFlow, NewMessage, NewOrg, Origin,
    RevisionPublication, Role, SiteOutcome, SiteSubmission, SiteTurnKey, Store, TurnState,
};
use poph_types::config::SiteChatConfig;
use poph_types::{
    AgentId, ConversationId, FlowId, FlowsConfig, JevGates, KnowledgeItemId, MessageId, OrgId,
    ProductId, PromptLocale, StructuredInstructions,
};
use serde::Deserialize;
use serde_json::{Value, json};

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
    "summary",
    "previous",
    "messages",
    "conversation",
    "channel",
    "service",
    "price",
    "product",
    "flow",
    "step",
    "fields",
    "actions",
    "current",
    "active",
    "execution",
    "source",
    "group",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Variant {
    En,
    PtBr,
    Es,
    Legacy,
}

impl Variant {
    const ALL: [Variant; 4] = [Variant::PtBr, Variant::En, Variant::Es, Variant::Legacy];

    fn locale(self) -> PromptLocale {
        match self {
            Variant::En | Variant::Legacy => PromptLocale::En,
            Variant::PtBr => PromptLocale::PtBr,
            Variant::Es => PromptLocale::Es,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Variant::En => "en",
            Variant::PtBr => "pt-BR",
            Variant::Es => "es",
            Variant::Legacy => "legacy",
        }
    }

    fn fixture(self) -> &'static str {
        match self {
            Variant::En => include_str!("fixtures/locales/turn_input_en.json"),
            Variant::PtBr => include_str!("fixtures/locales/turn_input_pt-BR.json"),
            Variant::Es => include_str!("fixtures/locales/turn_input_es.json"),
            Variant::Legacy => include_str!("fixtures/locales/turn_input_legacy.json"),
        }
    }
}

#[derive(Deserialize)]
struct Input {
    structured: Value,
    derived_from_json: bool,
    stored_markdown: String,
    customer_message: String,
    reply: String,
    knowledge_query: String,
    product_term: String,
    passages: Vec<PassageInput>,
    product: ProductInput,
    g6: CorrectionInput,
    guard: CorrectionInput,
    summary: SummaryInput,
    flow: FlowInput,
    site: SiteInput,
}

#[derive(Deserialize)]
struct PassageInput {
    title: String,
    group: String,
    text: String,
}

#[derive(Deserialize)]
struct ProductInput {
    name: String,
    category: String,
    price_text: String,
    price_cents: i64,
    unit: String,
    includes: String,
    excludes: String,
    conditions: String,
}

#[derive(Deserialize)]
struct CorrectionInput {
    question: String,
    draft: String,
    rewrite: String,
}

#[derive(Deserialize)]
struct SummaryInput {
    previous: String,
    messages: Vec<TranscriptInput>,
    reply: String,
}

#[derive(Deserialize)]
struct TranscriptInput {
    role: String,
    text: String,
}

#[derive(Deserialize)]
struct FlowInput {
    slug: String,
    name: String,
    description: String,
    source: String,
}

#[derive(Deserialize)]
struct SiteInput {
    message: String,
    reply: String,
}

fn load_input(variant: Variant) -> Input {
    serde_json::from_str(variant.fixture()).expect("the locale fixture is JSON")
}

fn recover_passages(input: &Input) -> Vec<RecoveredPassage> {
    input
        .passages
        .iter()
        .map(|passage| RecoveredPassage {
            item: KnowledgeItemId::generate(),
            title: passage.title.clone(),
            group: passage.group.clone(),
            text: passage.text.clone(),
            similarity: 0.9,
            relevance: 0.5,
        })
        .collect()
}

fn names_of_tools(inputs: &Input) -> Vec<String> {
    inputs.structured["tools"]
        .as_array()
        .expect("the fixture lists tools")
        .iter()
        .filter_map(|tool| tool.get("name").and_then(Value::as_str))
        .map(str::to_owned)
        .collect()
}

fn expected_offered_names(inputs: &Input, include_start: bool) -> Vec<String> {
    names_of_tools(inputs)
        .into_iter()
        .filter(|name| include_start || name != "fluxo_iniciar")
        .collect()
}

fn found_product(input: &Input, product: ProductId) -> FoundProduct {
    let source = &input.product;
    FoundProduct {
        product,
        name: source.name.clone(),
        category: source.category.clone(),
        price_text: source.price_text.clone(),
        price_cents: source.price_cents,
        unit: source.unit.clone(),
        includes: source.includes.clone(),
        exclui: source.excludes.clone(),
        conditions: source.conditions.clone(),
        similarity: 0.9,
        relevance: 0.5,
    }
}

struct Capture {
    scripts: Mutex<VecDeque<Script>>,
    requests: Mutex<Vec<Request>>,
}

impl Capture {
    fn new(scripts: Vec<Script>) -> Self {
        Self {
            scripts: Mutex::new(scripts.into()),
            requests: Mutex::new(Vec::new()),
        }
    }

    fn captured(&self) -> Vec<Request> {
        self.requests
            .lock()
            .expect("locks the captured requests")
            .clone()
    }
}

impl LlmProvider for Capture {
    fn stream<'a>(&'a self, request: Request) -> BoxFuture<'a, Result<LlmStream, LlmError>> {
        Box::pin(async move {
            validate_request(&request, true)?;
            self.requests
                .lock()
                .expect("locks the captured requests")
                .push(request);
            let script = self
                .scripts
                .lock()
                .expect("locks the scripts")
                .pop_front()
                .ok_or_else(|| {
                    LlmError::Configuration(
                        "capture provider without a script for this call".to_owned(),
                    )
                })?;
            match script {
                Script::Events(events) => {
                    Ok(Box::pin(stream::iter(events.into_iter().map(Ok))) as LlmStream)
                }
                Script::Failure(error) => Err(error),
                Script::Pending { .. } => Err(LlmError::Configuration(
                    "capture provider does not support pending scripts".to_owned(),
                )),
            }
        })
    }
}

struct FixtureKnowledge(Vec<RecoveredPassage>);

impl KnowledgeSearcher for FixtureKnowledge {
    fn search(
        &self,
        _org: OrgId,
        _agent: AgentId,
        _query: String,
        _parameters: SearchParameters,
    ) -> SearchFuture<'_> {
        let passages = self.0.clone();
        Box::pin(async move { Ok(passages) })
    }
}

struct FailingKnowledge;

impl KnowledgeSearcher for FailingKnowledge {
    fn search(
        &self,
        _org: OrgId,
        _agent: AgentId,
        _query: String,
        _parameters: SearchParameters,
    ) -> SearchFuture<'_> {
        Box::pin(async { Err(AgentError::Internal("mock".to_owned())) })
    }
}

struct FixtureProducts(ProductId, FoundProduct);

impl ProductSearcher for FixtureProducts {
    fn search(
        &self,
        _org: OrgId,
        _agent: AgentId,
        _term: String,
        _category: Option<String>,
        _parameters: ProductParameters,
    ) -> FutureProducts<'_> {
        let mut product = self.1.clone();
        product.product = self.0;
        Box::pin(async move { Ok(vec![product]) })
    }
}

struct Scenario {
    folder: PathBuf,
    store: Arc<Store>,
    memory: MetricsMemory,
    metrics: MetricsTurn,
    org: OrgId,
    agent: AgentId,
    conversation: ConversationId,
    inputs: Input,
}

struct Built {
    engine: TurnEngine,
    capture: Arc<Capture>,
    registry: Arc<DefaultRegistry>,
}

impl Scenario {
    fn new(variant: Variant) -> Self {
        let inputs = load_input(variant);
        let folder = std::env::temp_dir().join(format!(
            "poph-pl07-{}-{}-{}",
            variant.label(),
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
                name: format!("Org {}", variant.label()),
                slug: format!(
                    "org-{}-{}",
                    variant.label().to_lowercase(),
                    AgentId::generate()
                ),
                config_json: "{}".to_owned(),
            })
            .expect("creates the org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: format!("Agent {}", variant.label()),
                    slug: format!(
                        "agent-{}-{}",
                        variant.label().to_lowercase(),
                        AgentId::generate()
                    ),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
            .id;
        let structured_json =
            serde_json::to_string(&inputs.structured).expect("serializes the structured JSON");
        store
            .instructions()
            .save(
                org,
                agent,
                0,
                &structured_json,
                &inputs.stored_markdown,
                inputs.derived_from_json,
            )
            .expect("writes the instructions");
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
            .expect("opens the conversation")
            .id;
        Self {
            folder,
            store,
            memory: MetricsMemory::own(),
            metrics: MetricsTurn::own(),
            org,
            agent,
            conversation,
            inputs,
        }
    }

    fn say(&self, text: &str) -> MessageId {
        self.write_message(self.conversation, Role::User, Direction::Inbound, text)
    }

    fn write_message(
        &self,
        conversation: ConversationId,
        role: Role,
        direction: Direction,
        text: &str,
    ) -> MessageId {
        self.store
            .messages()
            .write(
                self.org,
                NewMessage {
                    conversation_id: conversation,
                    direction,
                    role,
                    text: text.to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                    origin: Origin::Agent,
                    author_name: None,
                },
            )
            .expect("writes the message")
            .id
    }

    fn open_conversation(&self) -> ConversationId {
        self.store
            .conversations()
            .create(
                self.org,
                NewConversation {
                    agent_id: self.agent,
                    integration_id: None,
                    channel: "cli".to_owned(),
                    external_peer: None,
                    target_department: None,
                },
            )
            .expect("opens the conversation")
            .id
    }

    fn adjust(&self, change: AgentChange) {
        let agent = self
            .store
            .agents()
            .get(self.org, self.agent)
            .expect("reads the agent");
        self.store
            .agents()
            .update(self.org, self.agent, agent.version, change)
            .expect("updates the agent");
    }

    fn create_agent(&self, structured: &Value, derived: bool, markdown: &str) -> AgentId {
        let agent = self
            .store
            .agents()
            .create(
                self.org,
                NewAgent {
                    name: "Site Agent".to_owned(),
                    slug: format!("site-agent-{}", AgentId::generate()),
                    ..NewAgent::default()
                },
            )
            .expect("creates the site agent")
            .id;
        let structured_json =
            serde_json::to_string(structured).expect("serializes the structured JSON");
        self.store
            .instructions()
            .save(self.org, agent, 0, &structured_json, markdown, derived)
            .expect("writes the site instructions");
        agent
    }

    fn save_instructions(&self, structured: &Value, derived: bool, markdown: &str) {
        let current = self
            .store
            .instructions()
            .get(self.org, self.agent)
            .expect("reads the instructions");
        let structured_json =
            serde_json::to_string(structured).expect("serializes the structured JSON");
        self.store
            .instructions()
            .save(
                self.org,
                self.agent,
                current.version,
                &structured_json,
                markdown,
                derived,
            )
            .expect("saves the instructions");
    }

    fn publish_flow(&self, flow: &FlowInput) -> (FlowId, String) {
        let created = self
            .store
            .flows()
            .create(
                self.org,
                NewFlow {
                    slug: flow.slug.clone(),
                    name: flow.name.clone(),
                    description: flow.description.clone(),
                    draft_source: flow.source.clone(),
                },
            )
            .expect("creates the flow");
        let compiled = compile(&flow.source, &FlowLimits::default());
        let ir = compiled.ir().expect("the fixture flow compiles");
        let start = ir.start.clone();
        let current = self
            .store
            .flows()
            .get(self.org, created.id)
            .expect("reads the flow");
        self.store
            .revisions()
            .publish_revision(
                self.org,
                created.id,
                RevisionPublication {
                    expected: current.version,
                    source: flow.source.clone(),
                    definition_json: serde_json::to_string(ir).expect("serializes the IR"),
                    schema_version: Some(ir.schema_version),
                    resolutions_json: "{}".to_owned(),
                    actor_kind: "system".to_owned(),
                    actor_id: None,
                },
            )
            .expect("publishes the revision");
        self.store
            .flows()
            .release(self.org, self.agent, created.id)
            .expect("releases the flow");
        (created.id, start)
    }

    fn build(
        &self,
        scripts: Vec<Script>,
        knowledge: Arc<dyn KnowledgeSearcher>,
        products: Arc<dyn ProductSearcher>,
    ) -> Built {
        self.build_with(scripts, knowledge, products, summary_off())
    }

    fn build_with(
        &self,
        scripts: Vec<Script>,
        knowledge: Arc<dyn KnowledgeSearcher>,
        products: Arc<dyn ProductSearcher>,
        summary: SummaryOptions,
    ) -> Built {
        let capture = Arc::new(Capture::new(scripts));
        let limiter = Arc::new(Limiter::new(LimitOptions::default(), MetricsMemory::own()));
        let engine = TurnEngine::new(
            Arc::clone(&self.store),
            ConfigHot::new(
                Arc::clone(&self.store),
                HotConfigOptions::default(),
                self.memory.clone(),
            ),
            limiter,
            Arc::clone(&capture) as Arc<dyn LlmProvider>,
            TurnOptions::default(),
            self.metrics.clone(),
        )
        .with_summary(summary);
        let config = Arc::clone(engine.hot_config());
        let knowledge_config = Arc::clone(&config);
        let registration = QueryKnowledge::registration(knowledge_config, knowledge);
        let registration = registration.with(SearchProduct::new_as_tool(config, products));
        let registration = cart::register(registration, Arc::clone(&self.store));
        let registration = library::register(registration, Arc::clone(&self.store));
        let registration = register_transfer_tool(registration, Arc::clone(&self.store));
        let registration = register_flow_tools(
            registration,
            Arc::clone(&self.store),
            &FlowsConfig::default(),
        );
        let registration = register_closing_tool(registration, Arc::clone(&self.store));
        let registry = Arc::new(registration);
        let tools: Arc<dyn ToolRegistry> = registry.clone();
        Built {
            engine: engine.with_tools(tools),
            capture,
            registry,
        }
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
            .expect("the turn runs")
    }

    fn site_structured(&self) -> Value {
        let mut structured = self.inputs.structured.clone();
        if let Some(tools) = structured.get_mut("tools").and_then(Value::as_array_mut) {
            tools.retain(|tool| {
                matches!(
                    tool.get("name").and_then(Value::as_str),
                    Some("consultar_base" | "buscar_produto")
                )
            });
        }
        structured
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn summary_off() -> SummaryOptions {
    SummaryOptions {
        active: false,
        ..SummaryOptions::default()
    }
}

fn text_script(text: &str) -> Script {
    Script::Events(vec![
        LlmEvent::Text(text.to_owned()),
        LlmEvent::Usage(Usage {
            input: 100,
            output: 20,
        }),
        LlmEvent::End(FinishReason::Completed),
    ])
}

fn calls_script(calls: Vec<ToolCall>) -> Script {
    let mut events: Vec<LlmEvent> = calls.into_iter().map(LlmEvent::Tool).collect();
    events.push(LlmEvent::Usage(Usage {
        input: 100,
        output: 10,
    }));
    events.push(LlmEvent::End(FinishReason::ToolCalls));
    Script::Events(events)
}

fn call_tool(id: &str, name: &str, arguments: Value) -> ToolCall {
    ToolCall {
        id: id.to_owned(),
        name: name.to_owned(),
        arguments,
    }
}

fn jev_response(choice: &str) -> JevResponse {
    let mut reply = JevResponse {
        choice: Some(choice.to_owned()),
        confidence: 1.0,
        ..JevResponse::default()
    };
    reply.probabilities.insert(choice.to_owned(), 1.0);
    reply
}

fn jev_engine(judge: Arc<FakeJev>, gates: JevGates) -> Arc<dyn GateEvaluator> {
    Arc::new(JevEngine::new(judge, gates, "jev-latest"))
}

fn g6_judge(draft: &str, rewrite: &str) -> Arc<FakeJev> {
    let draft = draft.to_owned();
    let rewrite = rewrite.to_owned();
    Arc::new(FakeJev::new(move |request: &JevRequest| {
        let candidate = request.state["resposta_candidata"]
            .as_str()
            .unwrap_or_default();
        let choice = if candidate == draft {
            Some(G6_REVIEW_PRICE)
        } else if candidate == rewrite {
            Some(G6_APPROVED)
        } else {
            None
        };
        let mut answers = BTreeMap::new();
        if let Some(choice) = choice {
            answers.insert(IdGate::G6.question_id().to_owned(), jev_response(choice));
        }
        Ok(BatchResponse {
            answers,
            tokens: 20,
            ..BatchResponse::default()
        })
    }))
}

fn guard_judge(guard: &'static str) -> Arc<FakeJev> {
    Arc::new(FakeJev::new(move |request: &JevRequest| {
        let mut answers = BTreeMap::new();
        if request.questions.contains_key(guard) {
            answers.insert(guard.to_owned(), jev_response(COMMITMENT_UNDUE));
        }
        Ok(BatchResponse {
            answers,
            tokens: 20,
            ..BatchResponse::default()
        })
    }))
}

fn without_backticks(text: &str) -> String {
    let mut output = String::new();
    for (index, segment) in text.split('`').enumerate() {
        if index % 2 == 0 {
            output.push_str(segment);
        }
    }
    output
}

fn tokens(text: &str) -> Vec<String> {
    text.split(|character: char| !character.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn english_words_in(text: &str) -> Vec<String> {
    let words = tokens(&without_backticks(text));
    let mut found: Vec<String> = ENGLISH_WORDS
        .iter()
        .filter(|word| words.iter().any(|token| token == *word))
        .map(|word| (*word).to_owned())
        .collect();
    if words
        .windows(2)
        .any(|pair| pair[0] == "do" && pair[1] == "not")
    {
        found.push("do not".to_owned());
    }
    found.sort();
    found.dedup();
    found
}

fn assert_no_english(text: &str, label: &str) {
    let found = english_words_in(text);
    assert!(
        found.is_empty(),
        "English prose in `{label}`: {found:?}\n{text}"
    );
}

fn spanish_markers() -> Vec<&'static str> {
    let context = ContextText::of(PromptLocale::Es);
    let runtime = RuntimeText::of(PromptLocale::Es);
    let tools = ToolsText::of(PromptLocale::Es);
    let composer = ComposerText::of(PromptLocale::Es);
    let flows = FlowsText::of(PromptLocale::Es);
    let raw = [
        context.conversation_label,
        context.service_label,
        context.summary_label,
        context.price_notice,
        context.price_notice_chosen,
        context.base_notice,
        context.products_intro,
        context.flows_tool_intro,
        context.flows_info_intro,
        runtime.summary_instruction,
        runtime.previous_summary_heading,
        runtime.new_messages_heading,
        runtime.update_line,
        runtime.g6_price,
        runtime.g6_transfer,
        runtime.g6_scope,
        runtime.g6_long,
        runtime.g6_tone,
        runtime.g6_generic,
        runtime.default_guard_safe_reply,
        runtime.guard_configuration_leak,
        runtime.guard_invented_information,
        runtime.guard_unauthorized_commitment,
        runtime.guard_third_party_leak,
        runtime.guard_unexecuted_claim,
        runtime.default_guard_guidance,
        tools.query_knowledge_description,
        tools.search_product_description,
        tools.cart_add_description,
        tools.cart_summary_description,
        tools.flow_action_description,
        tools.flow_start_description,
        tools.close_service_description,
        tools.query_required,
        tools.knowledge_search_error,
        tools.knowledge_empty,
        tools.product_required,
        tools.product_not_found,
        composer.security_heading,
        composer.security_reminder,
        composer.principles_heading,
        composer.scope_heading,
        composer.tone_heading,
        composer.tools_heading,
        composer.additional_instructions_heading,
        flows.flow_in_progress,
        flows.data_notice,
        flows.current_step,
        flows.fields_header,
        flows.actions_header,
        flows.map_header,
    ];
    raw.iter()
        .map(|marker| marker.split("{}").next().unwrap_or(marker).trim())
        .filter(|marker| marker.chars().count() >= 6)
        .collect()
}

fn assert_spanish(text: &str, label: &str) {
    let markers = spanish_markers();
    assert!(
        markers.iter().any(|marker| text.contains(marker)),
        "no Spanish catalogue text in `{label}`: {text}"
    );
}

fn assert_language(text: &str, variant: Variant, label: &str) {
    match variant {
        Variant::PtBr => assert_no_english(text, label),
        Variant::En | Variant::Legacy => assert!(
            !english_words_in(text).is_empty(),
            "no English prose in `{label}`: {text}"
        ),
        Variant::Es => assert_spanish(text, label),
    }
}

fn expected_effective_text(inputs: &Input, variant: Variant) -> String {
    let structured_json =
        serde_json::to_string(&inputs.structured).expect("serializes the structured JSON");
    assert_eq!(
        PromptLocale::resolve_structured_json(&structured_json),
        variant.locale(),
        "the locale resolves from the explicit tone.language key"
    );
    if variant == Variant::Legacy {
        assert!(
            PromptLocale::explicit_language_value(&structured_json).is_none(),
            "the legacy fixture has no explicit tone.language"
        );
    }
    if inputs.derived_from_json && PromptLocale::explicit_language_value(&structured_json).is_some()
    {
        compose_secure_instructions(
            &StructuredInstructions::from_tolerant_json(&structured_json)
                .expect("the structured fixture parses"),
        )
    } else {
        inputs.stored_markdown.clone()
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

fn strip_descriptions(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(key, _)| key.as_str() != "description")
                .map(|(key, child)| (key.clone(), strip_descriptions(child)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(strip_descriptions).collect()),
        other => other.clone(),
    }
}

fn definition_descriptions(tool: &poph_core::llm::Tool) -> Vec<String> {
    let mut output = Vec::new();
    collect_descriptions(
        &json!({
            "description": tool.description,
            "parameters": tool.parameters,
        }),
        &mut output,
    );
    output
}

fn tool_contract(tool: &poph_core::llm::Tool) -> Value {
    strip_descriptions(&json!({
        "name": tool.name,
        "description": tool.description,
        "parameters": tool.parameters,
    }))
}

struct Offered {
    contracts: BTreeMap<String, Value>,
    descriptions: BTreeMap<String, Vec<String>>,
    names: Vec<String>,
}

fn check_offered_definitions(
    requests: &[Request],
    registry: &DefaultRegistry,
    variant: Variant,
) -> Offered {
    let locale = variant.locale();
    let mut contracts: BTreeMap<String, Value> = BTreeMap::new();
    let mut descriptions: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut names: Vec<String> = Vec::new();
    for request in requests {
        let mut joined = String::new();
        for tool in &request.tools {
            let expected = registry
                .tool(&tool.name)
                .expect("the offered tool is registered")
                .definition(locale);
            assert_eq!(tool.name, expected.name, "offered tool name");
            assert_eq!(
                tool.description,
                expected.description,
                "description of {} in {}",
                tool.name,
                variant.label()
            );
            assert_eq!(
                tool.parameters,
                expected.parameters,
                "parameters of {} in {}",
                tool.name,
                variant.label()
            );
            let texts = definition_descriptions(tool);
            for text in &texts {
                if variant == Variant::PtBr {
                    assert_no_english(
                        text,
                        &format!("{} definition of {}", variant.label(), tool.name),
                    );
                }
                joined.push_str(text);
                joined.push('\n');
            }
            contracts
                .entry(tool.name.clone())
                .or_insert_with(|| tool_contract(tool));
            descriptions
                .entry(tool.name.clone())
                .or_insert_with(|| texts.clone());
            if !names.contains(&tool.name) {
                names.push(tool.name.clone());
            }
        }
        if !request.tools.is_empty() {
            assert_language(&joined, variant, "offered tool definitions");
        }
    }
    Offered {
        contracts,
        descriptions,
        names,
    }
}

fn assert_turn_requests(requests: &[Request], variant: Variant, prefix: &str) {
    assert!(
        !requests.is_empty(),
        "the turn captured at least one request"
    );
    for request in requests {
        match request.messages.first() {
            Some(LlmMessage::System(text)) => assert_eq!(
                text,
                prefix,
                "the stable prefix is the effective instructions text in {}",
                variant.label()
            ),
            other => panic!(
                "the request starts with the system prefix in {}: {other:?}",
                variant.label()
            ),
        }
        for message in &request.messages {
            if let LlmMessage::System(text) = message {
                assert_language(text, variant, "system message");
            }
        }
    }
}

fn tool_results(request: &Request) -> Vec<String> {
    request
        .messages
        .iter()
        .filter_map(|message| match message {
            LlmMessage::TransitionOutcome { content, .. } => Some(content.clone()),
            _ => None,
        })
        .collect()
}

fn last_user_text(request: &Request) -> String {
    request
        .messages
        .iter()
        .rev()
        .find_map(|message| match message {
            LlmMessage::User(parts) => {
                let text: String = parts
                    .iter()
                    .filter_map(|part| match part {
                        Part::Text(text) => Some(text.as_str()),
                        Part::Image { .. } => None,
                    })
                    .collect();
                (!text.is_empty()).then_some(text)
            }
            _ => None,
        })
        .unwrap_or_default()
}

fn assert_tool_result_language(requests: &[Request], variant: Variant) -> usize {
    let mut total = 0;
    for request in requests {
        for result in tool_results(request) {
            assert_language(&result, variant, "tool result");
            total += 1;
        }
    }
    total
}

fn assert_stored_row(scenario: &Scenario, variant: Variant) {
    let stored = scenario
        .store
        .instructions()
        .get(scenario.org, scenario.agent)
        .expect("reads the stored instructions");
    assert_eq!(
        stored.markdown,
        scenario.inputs.stored_markdown,
        "the stored markdown is unchanged in {}",
        variant.label()
    );
    assert_eq!(stored.derived_from_json, scenario.inputs.derived_from_json);
    let stored_structured: Value =
        serde_json::from_str(&stored.structured_json).expect("the stored structured JSON parses");
    assert_eq!(stored_structured, scenario.inputs.structured);
}

fn report(
    locale: &str,
    surface: &str,
    requests: &[Request],
    tool_results_count: usize,
    corrections: usize,
) {
    let systems: usize = requests
        .iter()
        .map(|request| {
            request
                .messages
                .iter()
                .filter(|message| matches!(message, LlmMessage::System(_)))
                .count()
        })
        .sum();
    let offered: usize = requests.iter().map(|request| request.tools.len()).sum();
    let results: usize = requests.iter().map(|r| tool_results(r).len()).sum();
    println!(
        "capture locale={locale} surface={surface} requests={} system_messages={systems} offered_definitions={offered} tool_results={results} tool_result_checks={tool_results_count} corrections={corrections}",
        requests.len()
    );
}

#[tokio::test]
async fn tool_call_definitions_and_results_follow_the_locale() {
    let mut contracts_by_variant: BTreeMap<&'static str, BTreeMap<String, Value>> = BTreeMap::new();
    let mut descriptions_by_variant: BTreeMap<&'static str, BTreeMap<String, Vec<String>>> =
        BTreeMap::new();
    let mut names_by_variant: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();
    for variant in Variant::ALL {
        let scenario = Scenario::new(variant);
        let product_id = ProductId::generate();
        let scripts = vec![
            calls_script(vec![call_tool(
                "call-knowledge",
                "consultar_base",
                json!({ "consulta": scenario.inputs.knowledge_query }),
            )]),
            calls_script(vec![call_tool(
                "call-product",
                "buscar_produto",
                json!({ "termo": scenario.inputs.product_term }),
            )]),
            text_script(&scenario.inputs.reply),
        ];
        let built = scenario.build(
            scripts,
            Arc::new(FixtureKnowledge(recover_passages(&scenario.inputs))),
            Arc::new(FixtureProducts(
                product_id,
                found_product(&scenario.inputs, product_id),
            )),
        );
        let prefix = expected_effective_text(&scenario.inputs, variant);
        let trigger = scenario.say(&scenario.inputs.customer_message);
        let summary = scenario
            .turn(&built.engine, scenario.conversation, trigger)
            .await;
        assert_eq!(summary.state, TurnState::Completed);
        assert_eq!(summary.text, scenario.inputs.reply);
        let requests = built.capture.captured();
        assert_eq!(requests.len(), 3);
        assert_turn_requests(&requests, variant, &prefix);
        let results = assert_tool_result_language(&requests, variant);
        assert_eq!(results, 3);
        assert_eq!(tool_results(&requests[2]).len(), 2);
        let knowledge_result = &tool_results(&requests[1])[0];
        let base_notice = ContextText::of(variant.locale()).base_notice;
        assert!(
            knowledge_result.contains(base_notice),
            "the knowledge tool result carries the localized base notice in {}",
            variant.label()
        );
        assert!(knowledge_result.contains(&scenario.inputs.passages[0].title));
        let product_result = &tool_results(&requests[2])[1];
        let intro = ContextText::of(variant.locale()).products_intro;
        assert!(
            product_result.contains(intro),
            "the product tool result carries the localized catalog notice in {}",
            variant.label()
        );
        assert!(product_result.contains(&scenario.inputs.product.name));
        let offered = check_offered_definitions(&requests, &built.registry, variant);
        assert_eq!(
            offered.names,
            expected_offered_names(&scenario.inputs, false)
        );
        contracts_by_variant.insert(variant.label(), offered.contracts);
        descriptions_by_variant.insert(variant.label(), offered.descriptions);
        names_by_variant.insert(variant.label(), offered.names);
        assert_stored_row(&scenario, variant);
        report(variant.label(), "tool_call", &requests, results, 0);
    }
    let reference = &contracts_by_variant["en"];
    for variant in Variant::ALL {
        let contracts = &contracts_by_variant[variant.label()];
        assert_eq!(
            contracts,
            reference,
            "tool names, schema keys and enums are preserved across locales for {}",
            variant.label()
        );
        assert_eq!(
            names_by_variant[variant.label()],
            names_by_variant["en"],
            "the offered tool names are identical across locales"
        );
    }
    for tool in &names_by_variant["en"] {
        let en = &descriptions_by_variant["en"][tool];
        let pt = &descriptions_by_variant["pt-BR"][tool];
        let es = &descriptions_by_variant["es"][tool];
        assert_eq!(en.len(), pt.len(), "description count of {tool}");
        assert_eq!(en.len(), es.len(), "description count of {tool}");
        for index in 0..en.len() {
            assert_ne!(
                en[index], pt[index],
                "pt-BR falls back to English in {tool}"
            );
            assert_ne!(es[index], en[index], "es falls back to English in {tool}");
            assert_ne!(es[index], pt[index], "es falls back to pt-BR in {tool}");
        }
    }
}

#[tokio::test]
async fn knowledge_passage_in_the_volatile_block_follows_the_locale() {
    for variant in Variant::ALL {
        let scenario = Scenario::new(variant);
        let product_id = ProductId::generate();
        let scripts = vec![text_script(&scenario.inputs.reply)];
        let built = scenario.build(
            scripts,
            Arc::new(FixtureKnowledge(recover_passages(&scenario.inputs))),
            Arc::new(FixtureProducts(
                product_id,
                found_product(&scenario.inputs, product_id),
            )),
        );
        let engine = built
            .engine
            .with_search(Arc::new(FixtureKnowledge(recover_passages(
                &scenario.inputs,
            ))));
        let prefix = expected_effective_text(&scenario.inputs, variant);
        let trigger = scenario.say(&scenario.inputs.customer_message);
        let summary = scenario.turn(&engine, scenario.conversation, trigger).await;
        assert_eq!(summary.state, TurnState::Completed);
        let requests = built.capture.captured();
        assert_eq!(requests.len(), 1);
        assert_turn_requests(&requests, variant, &prefix);
        let volatile = match requests[0].messages.get(1) {
            Some(LlmMessage::System(text)) => text.clone(),
            other => panic!("the volatile block is the second system message: {other:?}"),
        };
        assert!(volatile.contains("<knowledge_base>"));
        assert!(volatile.contains(ContextText::of(variant.locale()).base_notice));
        for passage in &scenario.inputs.passages {
            assert!(volatile.contains(&passage.title));
            assert!(volatile.contains(&passage.text));
        }
        assert_language(&volatile, variant, "knowledge volatile block");
        let offered = check_offered_definitions(&requests, &built.registry, variant);
        assert!(!offered.names.is_empty());
        assert_stored_row(&scenario, variant);
        report(variant.label(), "knowledge_passage", &requests, 0, 0);
    }
}

#[tokio::test]
async fn found_product_block_follows_the_locale() {
    for variant in Variant::ALL {
        let scenario = Scenario::new(variant);
        let product_id = ProductId::generate();
        let scripts = vec![text_script(&scenario.inputs.reply)];
        let built = scenario.build(
            scripts,
            Arc::new(FixtureKnowledge(recover_passages(&scenario.inputs))),
            Arc::new(FixtureProducts(
                product_id,
                found_product(&scenario.inputs, product_id),
            )),
        );
        let mut choices = BTreeMap::new();
        choices.insert(IdGate::G5.question_id().to_owned(), product_id.to_string());
        let judge = Arc::new(FakeJev::with_choices(choices));
        let engine = built
            .engine
            .with_products(Arc::new(FixtureProducts(
                product_id,
                found_product(&scenario.inputs, product_id),
            )))
            .with_jev(jev_engine(
                judge,
                JevGates {
                    g5: true,
                    ..JevGates::default()
                },
            ));
        let prefix = expected_effective_text(&scenario.inputs, variant);
        let trigger = scenario.say(&scenario.inputs.customer_message);
        let summary = scenario.turn(&engine, scenario.conversation, trigger).await;
        assert_eq!(summary.state, TurnState::Completed);
        let requests = built.capture.captured();
        assert_eq!(requests.len(), 1);
        assert_turn_requests(&requests, variant, &prefix);
        let volatile = match requests[0].messages.get(1) {
            Some(LlmMessage::System(text)) => text.clone(),
            other => panic!("the volatile block is the second system message: {other:?}"),
        };
        let context = ContextText::of(variant.locale());
        assert!(volatile.contains("<found_products>"));
        assert!(volatile.contains(context.price_notice_chosen));
        assert!(volatile.contains(&scenario.inputs.product.name));
        assert!(volatile.contains(&scenario.inputs.product.category));
        assert!(volatile.contains(&scenario.inputs.product.price_text));
        assert_language(&volatile, variant, "found product volatile block");
        check_offered_definitions(&requests, &built.registry, variant);
        assert_stored_row(&scenario, variant);
        report(variant.label(), "found_product", &requests, 0, 0);
    }
}

#[tokio::test]
async fn tool_errors_follow_the_locale() {
    for variant in Variant::ALL {
        let scenario = Scenario::new(variant);
        let product_id = ProductId::generate();
        let scripts = vec![
            calls_script(vec![
                call_tool("call-term", "buscar_produto", json!({})),
                call_tool(
                    "call-lookup",
                    "consultar_base",
                    json!({ "consulta": scenario.inputs.knowledge_query }),
                ),
            ]),
            text_script(&scenario.inputs.reply),
        ];
        let built = scenario.build(
            scripts,
            Arc::new(FailingKnowledge),
            Arc::new(FixtureProducts(
                product_id,
                found_product(&scenario.inputs, product_id),
            )),
        );
        let prefix = expected_effective_text(&scenario.inputs, variant);
        let trigger = scenario.say(&scenario.inputs.customer_message);
        let summary = scenario
            .turn(&built.engine, scenario.conversation, trigger)
            .await;
        assert_eq!(summary.state, TurnState::Completed);
        let requests = built.capture.captured();
        assert_eq!(requests.len(), 2);
        assert_turn_requests(&requests, variant, &prefix);
        let results = tool_results(&requests[1]);
        assert_eq!(results.len(), 2);
        let text = ToolsText::of(variant.locale());
        let expected_argument = format!("error: {}", text.product_required);
        let failure = AgentError::Internal("mock".to_owned());
        let expected_execution = format!(
            "error: {}",
            text.knowledge_search_error
                .replace("{}", &failure.to_string())
        );
        assert_eq!(results[0], expected_argument);
        assert_eq!(results[1], expected_execution);
        for result in &results {
            assert!(
                result.starts_with("error: "),
                "the error prefix stays: {result}"
            );
            assert_language(result, variant, "tool error result");
        }
        let recorded = scenario
            .store
            .turns()
            .get(scenario.org, summary.turn)
            .expect("reads the turn");
        let tools_json: Value =
            serde_json::from_str(&recorded.tools_json).expect("the tool record is JSON");
        let calls = tools_json["calls"]
            .as_array()
            .expect("the tool record lists calls");
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0]["reason"], "argument_invalid");
        assert_eq!(calls[1]["reason"], "execution_error");
        assert_eq!(calls[0]["state"], "refused");
        assert_eq!(calls[1]["state"], "refused");
        check_offered_definitions(&requests, &built.registry, variant);
        assert_stored_row(&scenario, variant);
        report(variant.label(), "tool_errors", &requests, results.len(), 0);
    }
}

#[tokio::test]
async fn flow_catalogue_and_step_block_follow_the_locale() {
    for variant in Variant::ALL {
        let scenario = Scenario::new(variant);
        let (flow_id, start) = scenario.publish_flow(&scenario.inputs.flow);
        let product_id = ProductId::generate();
        let catalogue_scripts = vec![text_script(&scenario.inputs.reply)];
        let catalogue = scenario.build(
            catalogue_scripts,
            Arc::new(FixtureKnowledge(recover_passages(&scenario.inputs))),
            Arc::new(FixtureProducts(
                product_id,
                found_product(&scenario.inputs, product_id),
            )),
        );
        let catalogue_engine = catalogue.engine.with_flows(&FlowsConfig::default());
        let prefix = expected_effective_text(&scenario.inputs, variant);
        let trigger = scenario.say(&scenario.inputs.customer_message);
        let summary = scenario
            .turn(&catalogue_engine, scenario.conversation, trigger)
            .await;
        assert_eq!(summary.state, TurnState::Completed);
        let requests = catalogue.capture.captured();
        assert_eq!(requests.len(), 1);
        assert_turn_requests(&requests, variant, &prefix);
        let volatile = match requests[0].messages.get(1) {
            Some(LlmMessage::System(text)) => text.clone(),
            other => panic!("the volatile block is the second system message: {other:?}"),
        };
        let context = ContextText::of(variant.locale());
        assert!(volatile.contains(ABRE_FLOWS));
        assert!(volatile.contains(context.flows_tool_intro.split("{}").next().unwrap_or("")));
        assert!(volatile.contains(&scenario.inputs.flow.slug));
        assert!(volatile.contains(&scenario.inputs.flow.name));
        assert_language(&volatile, variant, "flow catalogue block");
        let catalogue_offered = check_offered_definitions(&requests, &catalogue.registry, variant);
        assert_eq!(
            catalogue_offered.names,
            expected_offered_names(&scenario.inputs, true)
        );
        assert_stored_row(&scenario, variant);
        report(variant.label(), "flow_catalogue", &requests, 0, 0);

        let conversation = scenario.open_conversation();
        let step_scripts = vec![text_script(&scenario.inputs.reply)];
        let step = scenario.build(
            step_scripts,
            Arc::new(FixtureKnowledge(recover_passages(&scenario.inputs))),
            Arc::new(FixtureProducts(
                product_id,
                found_product(&scenario.inputs, product_id),
            )),
        );
        let mut choices = BTreeMap::new();
        choices.insert(
            IdGate::G9.question_id().to_owned(),
            scenario.inputs.flow.slug.clone(),
        );
        let judge = Arc::new(FakeJev::with_choices(choices));
        let step_engine = step
            .engine
            .with_flows(&FlowsConfig::default())
            .with_jev(jev_engine(
                judge,
                JevGates {
                    g9: true,
                    ..JevGates::default()
                },
            ));
        let trigger = scenario.write_message(
            conversation,
            Role::User,
            Direction::Inbound,
            &scenario.inputs.customer_message,
        );
        let summary = scenario.turn(&step_engine, conversation, trigger).await;
        assert_eq!(summary.state, TurnState::Completed);
        let requests = step.capture.captured();
        assert_eq!(requests.len(), 1);
        assert_turn_requests(&requests, variant, &prefix);
        let volatile = match requests[0].messages.get(1) {
            Some(LlmMessage::System(text)) => text.clone(),
            other => panic!("the volatile block is the second system message: {other:?}"),
        };
        let flows = FlowsText::of(variant.locale());
        assert!(volatile.contains(flows.data_notice));
        assert!(volatile.contains(flows.flow_in_progress.split("{}").next().unwrap_or("")));
        assert!(volatile.contains(flows.map_header));
        assert!(volatile.contains(&scenario.inputs.flow.name));
        assert_language(&volatile, variant, "flow step block");
        let opened = scenario
            .store
            .cases()
            .by_conversation(scenario.org, conversation)
            .expect("reads the case")
            .expect("the conversation has a case");
        let active = scenario
            .store
            .executions()
            .active_of_case(scenario.org, opened.id)
            .expect("reads the active execution")
            .expect("the flow execution is active");
        assert_eq!(active.flow_id, flow_id);
        assert_eq!(active.current_node, start);
        let step_offered = check_offered_definitions(&requests, &step.registry, variant);
        assert_eq!(
            step_offered.names,
            expected_offered_names(&scenario.inputs, false)
        );
        report(variant.label(), "flow_step", &requests, 0, 0);
    }
}

#[tokio::test]
async fn large_portuguese_flow_block_is_truncated_without_english() {
    let scenario = Scenario::new(Variant::PtBr);
    let large: FlowInput =
        serde_json::from_str(include_str!("fixtures/locales/turn_flow_large_pt-BR.json"))
            .expect("the large flow fixture is JSON");
    let (flow_id, start) = scenario.publish_flow(&large);
    let product_id = ProductId::generate();
    let scripts = vec![text_script(&scenario.inputs.reply)];
    let built = scenario.build(
        scripts,
        Arc::new(FixtureKnowledge(recover_passages(&scenario.inputs))),
        Arc::new(FixtureProducts(
            product_id,
            found_product(&scenario.inputs, product_id),
        )),
    );
    let mut choices = BTreeMap::new();
    choices.insert(IdGate::G9.question_id().to_owned(), large.slug.clone());
    let judge = Arc::new(FakeJev::with_choices(choices));
    let engine = built
        .engine
        .with_flows(&FlowsConfig::default())
        .with_jev(jev_engine(
            judge,
            JevGates {
                g9: true,
                ..JevGates::default()
            },
        ));
    let prefix = expected_effective_text(&scenario.inputs, Variant::PtBr);
    let trigger = scenario.say(&scenario.inputs.customer_message);
    let summary = scenario.turn(&engine, scenario.conversation, trigger).await;
    assert_eq!(summary.state, TurnState::Completed);
    let requests = built.capture.captured();
    assert_eq!(requests.len(), 1);
    assert_turn_requests(&requests, Variant::PtBr, &prefix);
    let volatile = match requests[0].messages.get(1) {
        Some(LlmMessage::System(text)) => text.clone(),
        other => panic!("the volatile block is the second system message: {other:?}"),
    };
    let flows = FlowsText::of(PromptLocale::PtBr);
    let prefix_text = flows.flow_in_progress.split("{}").next().unwrap_or("");
    let start_at = volatile
        .find(prefix_text)
        .expect("the rendered flow block starts in the volatile block");
    let block = volatile[start_at..].trim_end();
    let length = block.chars().count();
    assert!(
        length <= BLOCK_CAP,
        "the flow block respects BLOCK_CAP: {length}"
    );
    assert!(
        length > BLOCK_CAP - 500,
        "the flow block fills the cap before truncating: {length}"
    );
    assert!(
        block.ends_with('…'),
        "the truncated flow block ends with the marker"
    );
    assert!(block.contains(&start));
    assert!(block.contains(&large.name));
    assert_language(&volatile, Variant::PtBr, "large flow block");
    check_offered_definitions(&requests, &built.registry, Variant::PtBr);
    let opened = scenario
        .store
        .cases()
        .by_conversation(scenario.org, scenario.conversation)
        .expect("reads the case")
        .expect("the conversation has a case");
    let active = scenario
        .store
        .executions()
        .active_of_case(scenario.org, opened.id)
        .expect("reads the active execution")
        .expect("the flow execution is active");
    assert_eq!(active.flow_id, flow_id);
    assert_eq!(active.current_node, start);
    report("pt-BR", "large_flow_truncation", &requests, 0, 0);
}

#[tokio::test]
async fn g6_correction_follows_the_locale() {
    for variant in Variant::ALL {
        let scenario = Scenario::new(variant);
        let product_id = ProductId::generate();
        let scripts = vec![
            text_script(&scenario.inputs.g6.draft),
            text_script(&scenario.inputs.g6.rewrite),
        ];
        let built = scenario.build(
            scripts,
            Arc::new(FixtureKnowledge(recover_passages(&scenario.inputs))),
            Arc::new(FixtureProducts(
                product_id,
                found_product(&scenario.inputs, product_id),
            )),
        );
        let judge = g6_judge(&scenario.inputs.g6.draft, &scenario.inputs.g6.rewrite);
        let engine = built.engine.with_jev(jev_engine(
            judge,
            JevGates {
                g6: true,
                ..JevGates::default()
            },
        ));
        let prefix = expected_effective_text(&scenario.inputs, variant);
        let trigger = scenario.say(&scenario.inputs.g6.question);
        let summary = scenario.turn(&engine, scenario.conversation, trigger).await;
        assert_eq!(summary.state, TurnState::Completed);
        assert_eq!(summary.text, scenario.inputs.g6.rewrite);
        let requests = built.capture.captured();
        assert_eq!(requests.len(), 2);
        assert_turn_requests(&requests, variant, &prefix);
        let guidance = RuntimeText::of(variant.locale()).g6_guidance(G6_REVIEW_PRICE);
        let correction = last_user_text(&requests[1]);
        assert_eq!(correction, guidance);
        assert_language(&correction, variant, "g6 correction");
        assert_tool_result_language(&requests, variant);
        check_offered_definitions(&requests, &built.registry, variant);
        assert_stored_row(&scenario, variant);
        report(variant.label(), "g6_correction", &requests, 0, 1);
    }
}

#[tokio::test]
async fn guard_correction_follows_the_locale() {
    for variant in Variant::ALL {
        let scenario = Scenario::new(variant);
        let guard = GuardId::UnauthorizedCommitment;
        let jev_json = format!("{{\"guards\":{{\"{}\":true}}}}", guard.as_text());
        scenario.adjust(AgentChange {
            jev_json: Some(jev_json),
            ..AgentChange::default()
        });
        let product_id = ProductId::generate();
        let scripts = vec![
            text_script(&scenario.inputs.guard.draft),
            text_script(&scenario.inputs.guard.rewrite),
        ];
        let built = scenario.build(
            scripts,
            Arc::new(FixtureKnowledge(recover_passages(&scenario.inputs))),
            Arc::new(FixtureProducts(
                product_id,
                found_product(&scenario.inputs, product_id),
            )),
        );
        let judge = guard_judge(guard.as_text());
        let engine = built
            .engine
            .with_jev(jev_engine(judge, JevGates::default()));
        let prefix = expected_effective_text(&scenario.inputs, variant);
        let trigger = scenario.say(&scenario.inputs.guard.question);
        let summary = scenario.turn(&engine, scenario.conversation, trigger).await;
        assert_eq!(summary.state, TurnState::Completed);
        let runtime = RuntimeText::of(variant.locale());
        assert_eq!(summary.text, runtime.default_guard_safe_reply);
        let requests = built.capture.captured();
        assert_eq!(requests.len(), 2);
        assert_turn_requests(&requests, variant, &prefix);
        let guidance = runtime
            .guard_guidance(guard)
            .expect("the guard has a guidance text");
        let correction = last_user_text(&requests[1]);
        assert_eq!(correction, guidance);
        assert_language(&correction, variant, "guard correction");
        assert_tool_result_language(&requests, variant);
        check_offered_definitions(&requests, &built.registry, variant);
        assert_stored_row(&scenario, variant);
        report(variant.label(), "guard_correction", &requests, 0, 1);
    }
}

#[tokio::test]
async fn summary_request_follows_the_locale() {
    for variant in Variant::ALL {
        let scenario = Scenario::new(variant);
        scenario.adjust(AgentChange {
            max_context_tokens: Some(1_000),
            ..AgentChange::default()
        });
        for message in &scenario.inputs.summary.messages {
            let (role, direction) = match message.role.as_str() {
                "customer" => (Role::User, Direction::Inbound),
                _ => (Role::Assistant, Direction::Outbound),
            };
            scenario.write_message(scenario.conversation, role, direction, &message.text);
        }
        let previous = Summary {
            text: scenario.inputs.summary.previous.clone(),
            until: None,
        };
        scenario
            .store
            .conversations()
            .define_summary(scenario.org, scenario.conversation, &previous.encode())
            .expect("writes the previous summary");
        let product_id = ProductId::generate();
        let scripts = vec![
            text_script(&scenario.inputs.reply),
            text_script(&scenario.inputs.summary.reply),
        ];
        let built = scenario.build_with(
            scripts,
            Arc::new(FixtureKnowledge(recover_passages(&scenario.inputs))),
            Arc::new(FixtureProducts(
                product_id,
                found_product(&scenario.inputs, product_id),
            )),
            SummaryOptions {
                active: true,
                wait_provider: Duration::from_secs(5),
                time_maximum: Duration::from_secs(10),
                tokens_output: 400,
            },
        );
        let prefix = expected_effective_text(&scenario.inputs, variant);
        let trigger = scenario.say(&scenario.inputs.customer_message);
        let summary = scenario
            .turn(&built.engine, scenario.conversation, trigger)
            .await;
        assert_eq!(summary.state, TurnState::Completed);
        assert!(
            built
                .engine
                .wait_for_summaries(Duration::from_secs(10))
                .await,
            "the summary run finishes"
        );
        let requests = built.capture.captured();
        let locale = variant.locale();
        let runtime = RuntimeText::of(locale);
        let summary_requests: Vec<&Request> = requests
            .iter()
            .filter(|request| {
                matches!(
                    request.messages.first(),
                    Some(LlmMessage::System(text)) if text == runtime.summary_instruction
                )
            })
            .collect();
        assert_eq!(summary_requests.len(), 1, "one summary request is captured");
        let turn_requests: Vec<Request> = requests
            .iter()
            .filter(|request| {
                !matches!(
                    request.messages.first(),
                    Some(LlmMessage::System(text)) if text == runtime.summary_instruction
                )
            })
            .cloned()
            .collect();
        assert_eq!(turn_requests.len(), 1);
        assert_turn_requests(&turn_requests, variant, &prefix);
        let offered = check_offered_definitions(&turn_requests, &built.registry, variant);
        assert_eq!(
            offered.names,
            expected_offered_names(&scenario.inputs, false)
        );
        let summary_request = summary_requests[0];
        let system = match summary_request.messages.first() {
            Some(LlmMessage::System(text)) => text.clone(),
            other => panic!("the summary request starts with a system message: {other:?}"),
        };
        assert_eq!(system, runtime.summary_instruction);
        assert_language(&system, variant, "summary instruction");
        let body = match summary_request.messages.get(1) {
            Some(LlmMessage::User(parts)) => parts
                .iter()
                .filter_map(|part| match part {
                    Part::Text(text) => Some(text.as_str()),
                    Part::Image { .. } => None,
                })
                .collect::<String>(),
            other => panic!("the summary request carries the transcript: {other:?}"),
        };
        assert!(body.contains(&scenario.inputs.summary.previous));
        assert!(body.contains(runtime.previous_summary_heading));
        assert!(body.contains(runtime.new_messages_heading));
        assert!(body.contains(runtime.update_line));
        assert!(body.contains(runtime.customer_label));
        assert!(body.contains(runtime.agent_label));
        assert!(body.contains(&scenario.inputs.summary.messages[0].text));
        assert_language(&body, variant, "summary transcript");
        let conversation = scenario
            .store
            .conversations()
            .get(scenario.org, scenario.conversation)
            .expect("reads the conversation");
        let stored = Summary::decode(conversation.summary.as_deref());
        assert_eq!(stored.text, scenario.inputs.summary.reply);
        assert!(stored.until.is_some());
        assert_stored_row(&scenario, variant);
        report(
            variant.label(),
            "summary_request",
            std::slice::from_ref(summary_request),
            0,
            0,
        );
    }
}

#[tokio::test]
async fn site_chat_path_follows_the_locale() {
    for variant in Variant::ALL {
        let scenario = Scenario::new(variant);
        let site_structured = scenario.site_structured();
        let site_agent = scenario.create_agent(
            &site_structured,
            scenario.inputs.derived_from_json,
            &scenario.inputs.stored_markdown,
        );
        let (conversation, _) = scenario
            .store
            .site_chat()
            .create(scenario.org, site_agent, "browser".to_owned())
            .expect("opens the site conversation");
        let product_id = ProductId::generate();
        let scripts = vec![
            calls_script(vec![call_tool(
                "site-call",
                "consultar_base",
                json!({ "consulta": scenario.inputs.knowledge_query }),
            )]),
            text_script(&scenario.inputs.site.reply),
        ];
        let built = scenario.build(
            scripts,
            Arc::new(FixtureKnowledge(recover_passages(&scenario.inputs))),
            Arc::new(FixtureProducts(
                product_id,
                found_product(&scenario.inputs, product_id),
            )),
        );
        let engine = built
            .engine
            .with_search(Arc::new(FixtureKnowledge(recover_passages(
                &scenario.inputs,
            ))));
        let mut policy = SiteChatConfig::default();
        policy.allowed_tools.insert("consultar_base".to_owned());
        policy.allowed_tools.insert("buscar_produto".to_owned());
        let submission = scenario
            .store
            .site_chat()
            .submit(
                scenario.org,
                conversation,
                "site-key".to_owned(),
                scenario.inputs.site.message.clone(),
            )
            .expect("submits the site message");
        let turn = match submission {
            SiteSubmission::Accepted(_, turn) => turn,
            _ => panic!("the site message is accepted"),
        };
        let key = SiteTurnKey {
            org: scenario.org,
            conversation,
            turn,
        };
        let message = scenario
            .store
            .site_chat()
            .claim(key)
            .expect("claims the site turn")
            .expect("the site turn is queued")
            .1;
        let cancel = Cancellation::new();
        let reply = engine
            .run_site(
                SiteRun {
                    key,
                    agent: site_agent,
                    message,
                },
                &policy,
                &cancel,
                &mut NoopObserver,
            )
            .await
            .expect("the site turn runs");
        assert_eq!(reply.text, scenario.inputs.site.reply);
        scenario
            .store
            .site_chat()
            .finish(key, SiteOutcome::Success(reply))
            .expect("finishes the site turn");
        let requests = built.capture.captured();
        assert_eq!(requests.len(), 2);
        let expected_prefix = {
            let structured_json =
                serde_json::to_string(&site_structured).expect("serializes the structured JSON");
            if scenario.inputs.derived_from_json
                && PromptLocale::explicit_language_value(&structured_json).is_some()
            {
                compose_secure_instructions(
                    &StructuredInstructions::from_tolerant_json(&structured_json)
                        .expect("the site structured JSON parses"),
                )
            } else {
                scenario.inputs.stored_markdown.clone()
            }
        };
        assert_turn_requests(&requests, variant, &expected_prefix);
        let results = assert_tool_result_language(&requests, variant);
        assert_eq!(results, 1);
        let knowledge_result = &tool_results(&requests[1])[0];
        assert!(knowledge_result.contains(ContextText::of(variant.locale()).base_notice));
        assert!(knowledge_result.contains(&scenario.inputs.passages[0].title));
        let offered = check_offered_definitions(&requests, &built.registry, variant);
        assert_eq!(offered.names, vec!["buscar_produto", "consultar_base"]);
        assert_stored_row(&scenario, variant);
        report(variant.label(), "site_chat", &requests, results, 0);
    }
}

#[tokio::test]
async fn language_switch_on_live_hot_cache_uses_the_new_locale() {
    let scenario = Scenario::new(Variant::PtBr);
    let es_inputs = load_input(Variant::Es);
    let pt_inputs = &scenario.inputs;
    let product_id = ProductId::generate();
    let scripts = vec![
        text_script(&pt_inputs.reply),
        text_script(&es_inputs.reply),
        text_script(&es_inputs.reply),
    ];
    let built = scenario.build(
        scripts,
        Arc::new(FixtureKnowledge(recover_passages(&scenario.inputs))),
        Arc::new(FixtureProducts(
            product_id,
            found_product(&scenario.inputs, product_id),
        )),
    );
    let pt_prefix = expected_effective_text(&scenario.inputs, Variant::PtBr);
    let es_prefix = expected_effective_text(&es_inputs, Variant::Es);
    let trigger = scenario.say(&scenario.inputs.customer_message);
    let first = scenario
        .turn(&built.engine, scenario.conversation, trigger)
        .await;
    assert_eq!(first.state, TurnState::Completed);
    let first_requests = built.capture.captured();
    assert_eq!(first_requests.len(), 1);
    assert_turn_requests(&first_requests, Variant::PtBr, &pt_prefix);
    let first_offered = check_offered_definitions(&first_requests, &built.registry, Variant::PtBr);
    assert_eq!(
        first_offered.names,
        expected_offered_names(&scenario.inputs, false)
    );
    assert_stored_row(&scenario, Variant::PtBr);

    scenario.save_instructions(
        &es_inputs.structured,
        es_inputs.derived_from_json,
        &es_inputs.stored_markdown,
    );
    let trigger = scenario.write_message(
        scenario.conversation,
        Role::User,
        Direction::Inbound,
        &es_inputs.customer_message,
    );
    let second = scenario
        .turn(&built.engine, scenario.conversation, trigger)
        .await;
    assert_eq!(second.state, TurnState::Completed);
    let requests = built.capture.captured();
    assert_eq!(requests.len(), 2);
    assert_turn_requests(&requests[1..], Variant::Es, &es_prefix);
    assert_ne!(requests[0].messages.first(), requests[1].messages.first());
    assert!(
        scenario.memory.config_invalidated.value() >= 1,
        "the live hot cache invalidated the previous locale"
    );

    let trigger = scenario.write_message(
        scenario.conversation,
        Role::User,
        Direction::Inbound,
        &es_inputs.customer_message,
    );
    let third = scenario
        .turn(&built.engine, scenario.conversation, trigger)
        .await;
    assert_eq!(third.state, TurnState::Completed);
    let requests = built.capture.captured();
    assert_eq!(requests.len(), 3);
    assert_turn_requests(&requests[2..], Variant::Es, &es_prefix);
    assert!(
        scenario.memory.config_hits.value() >= 1,
        "the live hot cache serves the new locale without a restart"
    );
    let stored = scenario
        .store
        .instructions()
        .get(scenario.org, scenario.agent)
        .expect("reads the stored instructions");
    assert_eq!(
        serde_json::from_str::<Value>(&stored.structured_json)
            .expect("the stored structured JSON parses"),
        es_inputs.structured
    );
    assert_eq!(stored.markdown, es_inputs.stored_markdown);
    assert!(stored.derived_from_json);
    let offered = check_offered_definitions(&requests[1..], &built.registry, Variant::Es);
    assert_eq!(offered.names, expected_offered_names(&es_inputs, false));
    report("pt-BR->es", "language_switch", &requests, 0, 0);
}
