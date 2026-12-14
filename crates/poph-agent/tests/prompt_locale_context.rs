use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use futures::stream;
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::MetricsMemory;
use poph_agent::summary::{Resumidor, Summary, SummaryOptions};
use poph_agent::turn::{
    BlockVolatile, apply_note_of_effect, block_base_with_locale, block_catalog,
};
use poph_agent::{FoundProduct, RecoveredPassage, format_products};
use poph_core::llm::{
    FinishReason, LlmError, LlmEvent, LlmProvider, LlmStream, Message as LlmMessage, Part, Request,
    Usage,
};
use poph_jev::JevFlow;
use poph_store::{Direction, NewAgent, NewConversation, NewMessage, NewOrg, Origin, Role, Store};
use poph_types::{AgentId, KnowledgeItemId, OrgId, PromptLocale};
use serde::Deserialize;

const CASES: &[(&str, PromptLocale)] = &[
    ("en", PromptLocale::En),
    ("pt-BR", PromptLocale::PtBr),
    ("es", PromptLocale::Es),
];

const CATALOGUE_SEPARATOR: &str = "===== without the start tool =====";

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

#[derive(Deserialize)]
struct Input {
    now_ms: i64,
    channel: String,
    status: String,
    conversation: String,
    summary: String,
    passages: Vec<PassageInput>,
    catalogue: CatalogueInput,
    product: ProductInput,
    summary_reply: String,
    previous_summary: String,
    summary_messages: Vec<SummaryMessage>,
}

#[derive(Deserialize)]
struct PassageInput {
    title: String,
    group: String,
    text: String,
}

#[derive(Deserialize)]
struct CatalogueInput {
    flows: Vec<FlowInput>,
}

#[derive(Deserialize)]
struct FlowInput {
    id: String,
    name: String,
    when: String,
}

#[derive(Deserialize)]
struct ProductInput {
    id: String,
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
struct SummaryMessage {
    role: String,
    text: String,
}

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/tests/fixtures/locales/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn input(locale_file: &str) -> Input {
    let name = format!("context_input_{locale_file}.json");
    serde_json::from_str(&fixture(&name)).unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn write_golden(name: &str, text: &str) {
    use std::io::Write as _;
    let path = format!(
        "{}/tests/fixtures/locales/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut file = std::fs::File::create(&path).expect("creates the golden");
    file.write_all(text.as_bytes()).expect("writes the golden");
}

fn compare(actual: String, name: &str) {
    if std::env::var_os("POPH_BLESS").is_some() {
        write_golden(name, &actual);
        return;
    }
    assert_eq!(actual, fixture(name), "{name}");
}

fn passages_of(input: &Input) -> Vec<RecoveredPassage> {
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

fn flows_of(input: &Input) -> Vec<JevFlow> {
    input
        .catalogue
        .flows
        .iter()
        .map(|flow| JevFlow {
            id: flow.id.clone(),
            name: flow.name.clone(),
            when: flow.when.clone(),
            not_when: String::new(),
            examples: Vec::new(),
        })
        .collect()
}

fn product_of(input: &Input) -> FoundProduct {
    FoundProduct {
        product: input.product.id.parse().expect("product id"),
        name: input.product.name.clone(),
        category: input.product.category.clone(),
        price_text: input.product.price_text.clone(),
        price_cents: input.product.price_cents,
        unit: input.product.unit.clone(),
        includes: input.product.includes.clone(),
        exclui: input.product.excludes.clone(),
        conditions: input.product.conditions.clone(),
        similarity: 0.9,
        relevance: 0.5,
    }
}

fn catalogue_block(input: &Input, tool: bool, locale: PromptLocale) -> String {
    block_catalog(&flows_of(input), tool, locale).expect("the catalogue is not empty")
}

fn full_block(input: &Input, locale: PromptLocale) -> String {
    let passages = passages_of(input);
    let product = product_of(input);
    let flows = catalogue_block(input, true, locale);
    BlockVolatile {
        now_ms: input.now_ms,
        channel: &input.channel,
        status: &input.status,
        conversation: &input.conversation,
        summary: Some(&input.summary),
        passages: &passages,
        catalog_of_products: true,
        product_chosen: Some(&product),
        flows: Some(&flows),
        locale,
    }
    .build()
}

fn plain_block(input: &Input, locale: PromptLocale) -> String {
    BlockVolatile {
        now_ms: input.now_ms,
        channel: &input.channel,
        status: &input.status,
        conversation: &input.conversation,
        summary: None,
        passages: &[],
        catalog_of_products: true,
        product_chosen: None,
        flows: None,
        locale,
    }
    .build()
}

fn tokens(text: &str) -> Vec<String> {
    text.split(|character: char| !character.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn english_prose(text: &str) -> Option<String> {
    let words = tokens(text);
    ENGLISH_WORDS
        .iter()
        .find(|word| words.iter().any(|token| token == *word))
        .map(|word| (*word).to_owned())
}

fn assert_no_english_prose(text: &str, locale_file: &str, surface: &str) {
    if locale_file == "en" || std::env::var_os("POPH_BLESS").is_some() {
        return;
    }
    assert_eq!(
        english_prose(text),
        None,
        "{surface} in {locale_file} contains English prose: {text}"
    );
}

#[test]
fn full_volatile_block_matches_the_golden_in_every_language() {
    for (file, locale) in CASES {
        let input = input(file);
        let actual = full_block(&input, *locale);
        assert_no_english_prose(&actual, file, "the volatile block");
        compare(actual, &format!("context_full_{file}.txt"));
    }
}

#[test]
fn volatile_block_without_summary_or_knowledge_matches_the_golden() {
    for (file, locale) in CASES {
        let input = input(file);
        let actual = plain_block(&input, *locale);
        assert_no_english_prose(&actual, file, "the volatile block without summary");
        assert!(!actual.contains(poph_agent::locales::ContextText::of(*locale).summary_label));
        compare(actual, &format!("context_plain_{file}.txt"));
    }
}

#[test]
fn knowledge_block_matches_the_golden_in_every_language() {
    for (file, locale) in CASES {
        let input = input(file);
        let actual = block_base_with_locale(&passages_of(&input), *locale);
        assert_no_english_prose(&actual, file, "the knowledge block");
        compare(actual, &format!("context_knowledge_{file}.txt"));
    }
}

#[test]
fn flow_catalogue_block_matches_the_golden_with_and_without_the_start_tool() {
    for (file, locale) in CASES {
        let input = input(file);
        let with_tool = catalogue_block(&input, true, *locale);
        let without_tool = catalogue_block(&input, false, *locale);
        assert_ne!(with_tool, without_tool);
        assert_no_english_prose(&with_tool, file, "the flow catalogue with the start tool");
        assert_no_english_prose(
            &without_tool,
            file,
            "the flow catalogue without the start tool",
        );
        let actual = format!("{with_tool}\n{CATALOGUE_SEPARATOR}\n{without_tool}");
        compare(actual, &format!("context_catalogue_{file}.txt"));
    }
}

#[test]
fn chosen_product_block_matches_the_golden_in_every_language() {
    for (file, locale) in CASES {
        let input = input(file);
        let actual = format_products(&[product_of(&input)], *locale);
        assert_no_english_prose(&actual, file, "the chosen product block");
        compare(actual, &format!("context_products_{file}.txt"));
    }
}

#[test]
fn empty_product_list_matches_the_golden_in_every_language() {
    for (file, locale) in CASES {
        let input = input(file);
        let actual = format_products(&[], *locale);
        assert_no_english_prose(&actual, file, "the empty product list");
        assert_ne!(actual, format_products(&[product_of(&input)], *locale));
        compare(actual, &format!("context_products_empty_{file}.txt"));
    }
}

#[test]
fn effect_note_matches_the_golden_in_every_language() {
    for (file, locale) in CASES {
        let actual = apply_note_of_effect("x".to_owned(), 1, *locale);
        assert_no_english_prose(&actual, file, "the effect note");
        assert_eq!(apply_note_of_effect("x".to_owned(), 0, *locale), "x");
        compare(actual, &format!("context_effect_note_{file}.txt"));
    }
}

struct Capture {
    reply: String,
    requests: Mutex<Vec<Request>>,
}

impl LlmProvider for Capture {
    fn stream<'a>(&'a self, request: Request) -> BoxFuture<'a, Result<LlmStream, LlmError>> {
        Box::pin(async move {
            self.requests.lock().expect("lock").push(request);
            let events = vec![
                LlmEvent::Text(self.reply.clone()),
                LlmEvent::Usage(Usage {
                    input: 1,
                    output: 1,
                }),
                LlmEvent::End(FinishReason::Completed),
            ];
            Ok(Box::pin(stream::iter(events.into_iter().map(Ok))) as LlmStream)
        })
    }
}

struct SummaryScenario {
    store: Arc<Store>,
    org: OrgId,
    conversation: poph_types::ConversationId,
    agent: AgentId,
}

fn summary_scenario(label: &str, input: &Input) -> SummaryScenario {
    let folder: PathBuf = std::env::temp_dir().join(format!(
        "poph-pl03-{label}-{}-{}",
        std::process::id(),
        AgentId::generate()
    ));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("creates the folder");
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
    let agent = store
        .agents()
        .create(
            org,
            NewAgent {
                name: format!("Agent {label}"),
                slug: format!("agent-{label}-{}", AgentId::generate()),
                model: "test-model".to_owned(),
                max_context_tokens: 1_000,
                ..NewAgent::default()
            },
        )
        .expect("creates the agent")
        .id;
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
        .expect("creates the conversation")
        .id;
    for message in &input.summary_messages {
        let (role, direction) = match message.role.as_str() {
            "customer" => (Role::User, Direction::Inbound),
            _ => (Role::Assistant, Direction::Outbound),
        };
        store
            .messages()
            .write(
                org,
                NewMessage {
                    conversation_id: conversation,
                    direction,
                    role,
                    text: message.text.clone(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                    origin: Origin::Agent,
                    author_name: None,
                },
            )
            .expect("writes the message");
    }
    let previous = Summary {
        text: input.previous_summary.clone(),
        until: None,
    };
    store
        .conversations()
        .define_summary(org, conversation, &previous.encode())
        .expect("writes the previous summary");
    SummaryScenario {
        store,
        org,
        conversation,
        agent,
    }
}

async fn run_summary(input: &Input, locale: PromptLocale, label: &str) -> (String, String) {
    let scenario = summary_scenario(label, input);
    let provider = Arc::new(Capture {
        reply: input.summary_reply.clone(),
        requests: Mutex::new(Vec::new()),
    });
    let limiter = Arc::new(Limiter::new(LimitOptions::default(), MetricsMemory::own()));
    let resumidor = Arc::new(Resumidor::new(
        Arc::clone(&scenario.store),
        Arc::clone(&provider) as Arc<dyn LlmProvider>,
        limiter,
        SummaryOptions {
            active: true,
            wait_provider: Duration::from_secs(5),
            time_maximum: Duration::from_secs(10),
            tokens_output: 400,
        },
    ));
    resumidor.schedule(
        scenario.org,
        scenario.conversation,
        "test-model".to_owned(),
        locale,
    );
    assert!(
        resumidor.wait_ocioso(Duration::from_secs(10)).await,
        "the summary run finishes"
    );
    let request = {
        let requests = provider.requests.lock().expect("lock");
        requests
            .first()
            .expect("the summarizer called the provider")
            .clone()
    };
    let system = match request.messages.first() {
        Some(LlmMessage::System(text)) => text.clone(),
        other => panic!("the summary request starts with a system message: {other:?}"),
    };
    let user = match request.messages.get(1) {
        Some(LlmMessage::User(parts)) => parts
            .iter()
            .filter_map(|part| match part {
                Part::Text(text) => Some(text.as_str()),
                Part::Image { .. } => None,
            })
            .collect::<String>(),
        other => panic!("the summary request carries the transcript: {other:?}"),
    };
    let registration = scenario
        .store
        .conversations()
        .get(scenario.org, scenario.conversation)
        .expect("reads the conversation");
    let raw = registration.summary.expect("the summary is stored");
    let stored = Summary::decode(Some(&raw));
    assert_eq!(stored.text, input.summary_reply);
    assert_eq!(stored.encode(), raw);
    assert!(stored.until.is_some());
    assert!(
        scenario
            .store
            .agents()
            .get(scenario.org, scenario.agent)
            .is_ok(),
        "the agent stays readable"
    );
    (system, user)
}

#[tokio::test]
async fn summarizer_instruction_and_transcript_follow_the_locale() {
    for (file, locale) in CASES {
        let input = input(file);
        let (system, user) = run_summary(&input, *locale, file).await;
        assert!(
            user.contains(&input.previous_summary),
            "the previous summary is preserved in {file}"
        );
        assert!(
            user.contains(&input.summary_messages[0].text),
            "the transcript keeps the customer text in {file}"
        );
        let actual = format!("{system}\n\n{user}");
        assert_no_english_prose(&actual, file, "the summary request");
        compare(actual, &format!("context_summary_{file}.txt"));
    }
}
