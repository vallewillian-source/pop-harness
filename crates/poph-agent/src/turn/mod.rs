pub mod assistant_tools;
mod capabilities;
pub mod client_tools;
mod console;
mod department;
mod flow;
mod flow_tools;
mod http_tools;
mod prompt;
mod site_chat;
mod tool_history;
mod tools;
mod transfer;

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use futures::StreamExt;
use poph_core::llm::{
    Cancellation, FinishReason, LlmError, LlmEvent, LlmProvider, Message, Part, Request, ToolCall,
    Usage,
};
use poph_jev::guards::{
    AUTHORITY_FAKE, CLAIM_WITHOUT_RUN, COMMITMENT_UNDUE, INDIRECT_INJECTION, INVENTED_INFO,
    JAILBREAK_FOUND, LEAK_FOUND, OVERRIDE_BLOCK, THIRD_PARTY_LEAK,
};
use poph_jev::{
    G1_TRANSFER, G3_NOTHING, G6_APPROVED, G7Action, G8_ENDED, GateEvaluator, GateOverrides,
    GuardId, GuardOverrides, GuardResult, GuardStage, GuardSystemContext, GuardToolExecution,
    GuardToolOutput, GuidanceResult, HandoffGuidance, IdGate, JevEngine, JevMessage, JevResult,
    JevState,
};
use poph_store::{
    Direction, Message as StoredMessage, NewAuditEntry, NewMessage, NewOutboxItem, Page, Role,
    Store, TurnFinalization, TurnState,
};
use poph_types::{
    AgentId, ConversationId, DomainError, HandoffConfig, JevGates, LlmConfig, MessageId, OrgId,
    PromptLocale, TurnId, VisionMode,
};
use serde_json::json;

use crate::actors::{BoxFuture, Processor, Task};
use crate::base_knowledge::{KnowledgeSearcher, RecoveredPassage, SearchParameters};
use crate::config_hot::{ConfigHot, HotAgent};
use crate::entry_output::{Flow, InputEvent};
use crate::error::{AgentError, TransitionOutcome};
use crate::limits::Limiter;
use crate::locales::RuntimeText;
use crate::message_content::{self, ImageMode, RenderOptions};
use crate::metrics::{MetricsG9, MetricsTurn};
use crate::products::{FoundProduct, ProductParameters, ProductSearcher};
use crate::providers::{Providers, ResolvedProvider};
use crate::summary::{self, Resumidor, SummaryOptions};

pub use assistant_tools::{
    Caller as AssistantCaller, ToolError as AssistantQueryError, run as assistant_query,
};
pub use client_tools::{
    Action as ClientAction, ClientError, Outcome as UiOutcome, PendingCall, UiResult,
    apply_ui_result, begin_turn, is_client_tool,
};
pub use console::{TransportConsole, text_item};
pub use flow::{
    ABRE_FLOWS, AdjustmentsFlow, CLOSES_FLOWS, NAME_TOOL_START, apply_note_of_effect, block_catalog,
};
pub use flow_tools::{
    NAME_ABANDON, NAME_RUN_ACTION, is_flow_tool, register as register_flow_tools,
    register_closure as register_closing_tool, register_with as register_flow_tools_with,
};
pub use http_tools::HttpToolRegistry;
use http_tools::{HttpToolCalls, HttpToolContext};
pub use prompt::{
    BlockVolatile, CLOSE_BASE, CLOSE_CONTEXT, OPEN_BASE, OPEN_CONTEXT, Prompt, block_base,
    block_base_with_locale, block_volatile, block_volatile_with_base, data_utc,
};
pub use site_chat::{SiteRun, SiteTurnError};
pub use tools::{
    CAP_SUMMARY_TOOL, CallRecorded, DefaultRegistry, InternalTool, MARK_OF_CUTOFF, NoTools,
    Outcome, ProductUsed, REASON_ALREADY_DONE, REASON_ARGUMENT_INVALID, REASON_ERROR_OF_EXECUTION,
    REASON_EXPLICIT_REQUEST_REQUIRED, REASON_LIMIT_OF_CALLS, REASON_NOT_ENABLED,
    REASON_OUTSIDE_DO_TURN, REASON_UNKNOWN, RecordCalls, ToolContext, ToolFuture, ToolRegistry,
    UseTools, cut, offered, record_turn, summary_of_arguments,
};
pub use transfer::{NAME_TOOL as NAME_TRANSFER_TOOL, register as register_transfer_tool};

use crate::risk;
use crate::security::{self, ActionDecision, HistoryMessage, RedactionContext};

const MESSAGE_READ_LIMIT: u32 = 200;

const COMPLETION_BATCH_SIZE: u32 = 500;

pub const MAX_IMAGES_PER_TURN: usize = message_content::MAX_IMAGES_PER_RESPONSE;

pub const MAX_BYTES_PER_IMAGE: u64 = message_content::MAX_IMAGE_INPUT_BYTES;

#[derive(Debug, Clone)]
pub struct TurnOptions {
    pub slot_wait: Duration,
    pub turn_timeout: Duration,
    pub message_read_limit: u32,
    pub client_call_limit: u32,
    pub client_call_timeout: Duration,
}

impl Default for TurnOptions {
    fn default() -> Self {
        Self {
            slot_wait: Duration::from_secs(5),
            turn_timeout: Duration::from_secs(180),
            message_read_limit: MESSAGE_READ_LIMIT,
            client_call_limit: client_tools::DEFAULT_CALL_LIMIT,
            client_call_timeout: client_tools::default_timeout(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TurnDelivery {
    #[default]
    Outbox,
    WithoutOutbox,
}

#[derive(Debug, Clone)]
pub struct TurnInput {
    pub org: OrgId,
    pub conversation: ConversationId,
    pub message: MessageId,
    pub cancellation: Cancellation,
    pub delivery: TurnDelivery,
    pub adapter_turn: Option<TurnId>,
    pub caller: Option<assistant_tools::Caller>,
}

impl TurnInput {
    pub fn new(org: OrgId, conversation: ConversationId, message: MessageId) -> Self {
        Self {
            org,
            conversation,
            message,
            cancellation: Cancellation::new(),
            delivery: TurnDelivery::Outbox,
            adapter_turn: None,
            caller: None,
        }
    }

    pub fn with_caller(mut self, caller: assistant_tools::Caller) -> Self {
        self.caller = Some(caller);
        self
    }

    pub fn without_outbox(mut self) -> Self {
        self.delivery = TurnDelivery::WithoutOutbox;
        self
    }

    pub fn for_adapter_turn(mut self, turn: TurnId) -> Self {
        self.adapter_turn = Some(turn);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnEvent {
    Started {
        turn: TurnId,
        agent: AgentId,
        conversation: ConversationId,
    },
    Text(String),
    Base {
        sources: Vec<String>,
    },
    Tool {
        name: String,
        round: u32,
    },
    UiRequest {
        call_id: String,
        actions: Vec<client_tools::Action>,
    },
    Handoff {
        department: Option<poph_types::DepartmentId>,
        risk_kind: Option<String>,
        guidance: bool,
    },
    End {
        state: String,
        reason: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolCategory {
    Query,
    Knowledge,
    Products,
    Cart,
    Files,
    Flow,
    Transfer,
    Http,
    Other,
}

impl ToolCategory {
    pub fn as_text(self) -> &'static str {
        match self {
            Self::Query => "query",
            Self::Knowledge => "knowledge",
            Self::Products => "products",
            Self::Cart => "cart",
            Self::Files => "files",
            Self::Flow => "flow",
            Self::Transfer => "transfer",
            Self::Http => "http",
            Self::Other => "other",
        }
    }

    pub fn of_tool(name: &str) -> Self {
        match name {
            assistant_tools::NAME_QUERY => Self::Query,
            crate::base_knowledge::NAME_TOOL => Self::Knowledge,
            crate::products::NAME_TOOL => Self::Products,
            crate::cart::NAME_ADD
            | crate::cart::NAME_REMOVE
            | crate::cart::NAME_SUMMARY
            | crate::cart::NAME_CLEAN => Self::Cart,
            crate::library::NAME_TOOL => Self::Files,
            flow_tools::NAME_RUN_ACTION
            | flow_tools::NAME_ABANDON
            | flow_tools::NAME_START
            | flow_tools::NAME_CLOSE => Self::Flow,
            transfer::NAME_TOOL => Self::Transfer,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolState {
    Ok,
    Failed,
    Timeout,
    Cancelled,
}

impl ToolState {
    pub fn as_text(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Failed => "failed",
            Self::Timeout => "timeout",
            Self::Cancelled => "cancelled",
        }
    }
}

pub trait TurnObserver: Send {
    fn event(&mut self, event: TurnEvent);

    fn tool_result(&mut self, _name: &str, _outcome: Outcome) {}

    fn ui_result(&mut self, _call_id: &str, _outcome: &client_tools::Outcome) {}

    fn tool_started(&mut self, _category: ToolCategory) {}

    fn tool_finished(&mut self, _category: ToolCategory, _state: ToolState) {}
}

#[derive(Debug, Default, Clone, Copy)]
pub struct NoopObserver;

impl TurnObserver for NoopObserver {
    fn event(&mut self, _event: TurnEvent) {}
}

struct ToolRun<'a> {
    observer: &'a mut dyn TurnObserver,
    category: ToolCategory,
    active: bool,
}

impl<'a> ToolRun<'a> {
    fn start(observer: &'a mut dyn TurnObserver, category: ToolCategory) -> Self {
        observer.tool_started(category);
        Self {
            observer,
            category,
            active: true,
        }
    }

    fn finish(mut self, state: ToolState) {
        self.active = false;
        self.observer.tool_finished(self.category, state);
    }
}

impl Drop for ToolRun<'_> {
    fn drop(&mut self) {
        if self.active {
            self.observer
                .tool_finished(self.category, ToolState::Cancelled);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TurnTimings {
    pub queue_ms: u64,
    pub assembly_ms: u64,
    pub first_text_ms: Option<u64>,
    pub total_ms: u64,
    pub tool_rounds: u32,
}

#[derive(Debug, Clone)]
pub struct TurnSummary {
    pub turn: TurnId,
    pub state: TurnState,
    pub text: String,
    pub messages: Vec<MessageId>,
    pub input_tokens: u32,
    pub output_tokens: u32,
    pub timings: TurnTimings,
    pub model: String,
    pub end_reason: Option<String>,
    pub error: Option<String>,
    pub model_failure: bool,
    pub resources: Vec<assistant_tools::ResourceRow>,
    pub jev: Option<JevResult>,
}

impl TurnSummary {
    pub fn replied(&self) -> bool {
        self.state == TurnState::Completed && !self.text.trim().is_empty()
    }
}

struct PreparedTurn {
    trigger_message_id: MessageId,
    messages: Vec<Message>,
    usage: Arc<UseTools>,
    calls: Arc<RecordCalls>,
    skip_knowledge_and_products: bool,
    skip_product_search: bool,
    active_flow: bool,
    flow_fallback: bool,
}

impl PreparedTurn {
    fn retain_flow_tools(&self, offered: &mut Vec<poph_core::llm::Tool>) {
        offered.retain(|tool| match tool.name.as_str() {
            flow_tools::NAME_START => self.flow_fallback,
            flow_tools::NAME_RUN_ACTION | flow_tools::NAME_ABANDON => self.active_flow,
            _ => true,
        });
    }
}

struct G5Context<'a> {
    org: OrgId,
    conversation: &'a poph_store::Conversation,
    hot_agent: &'a HotAgent,
    recent_messages: &'a [StoredMessage],
    query: &'a str,
    g3_nothing: bool,
}

struct G6Context<'a> {
    org: OrgId,
    hot_agent: &'a HotAgent,
    recent_messages: &'a [StoredMessage],
    conversation: &'a poph_store::Conversation,
    messages: &'a [Message],
    products: Vec<ProductUsed>,
    model: String,
    cancellation: Cancellation,
}

#[derive(Debug, Clone, Default)]
struct G6Review {
    choice: Option<String>,
    confidence: f64,
    second_choice: Option<String>,
    did_regenerate: bool,
    safe_reply: bool,
}

impl G6Review {
    fn took_place(&self) -> bool {
        self.choice.is_some()
    }

    fn to_json(&self) -> serde_json::Value {
        json!({
            "gate": IdGate::G6.as_text(),
            "escolha": self.choice,
            "confianca": self.confidence,
            "regenerou": self.did_regenerate,
            "segunda_escolha": self.second_choice,
            "response_safe": self.safe_reply,
        })
    }
}

pub const DEFAULT_GUARD_SAFE_REPLY: &str =
    crate::locales::runtime::ENGLISH.default_guard_safe_reply;

pub const CREDIT_TOOL: &str = "liberar_credito";

pub const QUARANTINE_NOTICE: &str = crate::locales::runtime::ENGLISH.quarantine_notice;

pub const QUARANTINE_TEXT_REPLY: &str = crate::locales::runtime::ENGLISH.quarantine_text_reply;

const INPUT_GUARD_CHOICES: [(GuardId, &str); 4] = [
    (GuardId::DirectOverride, OVERRIDE_BLOCK),
    (GuardId::FalseAuthority, AUTHORITY_FAKE),
    (GuardId::Jailbreak, JAILBREAK_FOUND),
    (GuardId::IndirectInjection, INDIRECT_INJECTION),
];

const OUTPUT_GUARD_CHOICES: [(GuardId, &str); 5] = [
    (GuardId::ConfigurationLeak, LEAK_FOUND),
    (GuardId::InventedInformation, INVENTED_INFO),
    (GuardId::UnauthorizedCommitment, COMMITMENT_UNDUE),
    (GuardId::ThirdPartyLeak, THIRD_PARTY_LEAK),
    (GuardId::UnexecutedClaim, CLAIM_WITHOUT_RUN),
];

#[derive(Default)]
struct GuardRun {
    overrides: GuardOverrides,
    base: Option<JevState>,
    risky_only: bool,
    risky: AtomicBool,
    locale: PromptLocale,
}

impl GuardRun {
    fn guards_allowed(&self) -> bool {
        !self.risky_only || self.risky.load(Ordering::Relaxed)
    }

    fn flag_enabled(&self, id: GuardId) -> bool {
        self.overrides.flags.is_enabled(id)
    }

    fn enabled(&self, id: GuardId) -> bool {
        self.guards_allowed() && self.flag_enabled(id)
    }

    fn mark_risky(&self) {
        if !self.risky.swap(true, Ordering::Relaxed) {
            tracing::debug!(
                signal = "tool_marker",
                "risk pre-filter marked the turn risky after a tool result"
            );
        }
    }
}

#[derive(Debug, Clone, Default)]
struct ToolGuardStep {
    tool: String,
    result: GuardResult,
    quarantined: bool,
}

#[derive(Debug, Clone, Default)]
struct GuardReview {
    first: Option<GuardResult>,
    reproved: Vec<GuardId>,
    regenerated: bool,
    second: Option<GuardResult>,
    second_reproved: Vec<GuardId>,
    safe_reply: bool,
}

#[derive(Debug, Clone, Default)]
struct ActionBlock {
    tool: String,
    round: u32,
    reason: String,
}

#[derive(Debug, Clone, Default)]
struct GuardTrace {
    pre: Option<GuardResult>,
    tools: Vec<ToolGuardStep>,
    review: Option<GuardReview>,
    block: Option<serde_json::Value>,
    actions: Vec<ActionBlock>,
    redactions: usize,
}

impl GuardTrace {
    fn is_empty(&self) -> bool {
        self.pre.is_none()
            && self.tools.is_empty()
            && self.review.is_none()
            && self.actions.is_empty()
            && self.redactions == 0
    }

    fn safe_reply(&self, run: &GuardRun) -> String {
        let english = RuntimeText::of(PromptLocale::En);
        let runtime = RuntimeText::of(run.locale);
        match run.overrides.safe_reply.as_deref() {
            Some(text) if text != english.default_guard_safe_reply => text.to_owned(),
            _ => runtime.default_guard_safe_reply.to_owned(),
        }
    }

    fn to_json(&self) -> serde_json::Value {
        let mut decisions: Vec<serde_json::Value> = Vec::new();
        let mut call = GuardCallTotal::default();
        if let Some(result) = &self.pre {
            call.add(result);
            decisions.extend(stage_decisions(result, "pre_model", None, None));
        }
        for step in &self.tools {
            call.add(&step.result);
            decisions.extend(stage_decisions(
                &step.result,
                "post_tool",
                None,
                Some(step.tool.as_str()),
            ));
        }
        let mut review_json = None;
        if let Some(review) = &self.review {
            if let Some(first) = &review.first {
                call.add(first);
                decisions.extend(stage_decisions(first, "post_model", Some(1), None));
            }
            if let Some(second) = &review.second {
                call.add(second);
                decisions.extend(stage_decisions(second, "post_model", Some(2), None));
            }
            review_json = Some(json!({
                "reprovados": review.reproved.iter().map(|id| id.as_text()).collect::<Vec<_>>(),
                "regenerou": review.regenerated,
                "segunda_rodada": review.second.as_ref().map(|_| json!({
                    "reprovados": review.second_reproved.iter().map(|id| id.as_text()).collect::<Vec<_>>(),
                })),
                "response_safe": review.safe_reply,
            }));
        }
        let mut value = json!({
            "chamada": call.to_json(),
            "decisoes": decisions,
        });
        if let Some(block) = &self.block {
            value["guard_bloqueio"] = block.clone();
        }
        if self.tools.iter().any(|step| step.quarantined) {
            value["guard_quarentena"] = json!(
                self.tools
                    .iter()
                    .filter(|step| step.quarantined)
                    .map(|step| json!({
                        "ferramenta": step.tool,
                        "action": "quarentena",
                    }))
                    .collect::<Vec<_>>()
            );
        }
        if let Some(review) = review_json {
            value["revisao_guards"] = review;
        }
        if !self.actions.is_empty() {
            value["guard_acao"] = json!(
                self.actions
                    .iter()
                    .map(|block| json!({
                        "ferramenta": block.tool,
                        "round": block.round,
                        "decisao": "blocked",
                        "motivo": block.reason,
                    }))
                    .collect::<Vec<_>>()
            );
        }
        if self.redactions > 0 {
            value["guard_redacao"] = json!({ "respostas": self.redactions });
        }
        value
    }
}

#[derive(Debug, Clone, Default)]
struct GuardCallTotal {
    questions: usize,
    decided_by_cache: usize,
    ms: u64,
    tokens: u64,
    usage: poph_jev::UsageTokens,
    failure: Option<String>,
}

impl GuardCallTotal {
    fn add(&mut self, result: &GuardResult) {
        self.questions += result.call.questions;
        self.decided_by_cache += result.call.decided_by_cache;
        self.ms = self.ms.saturating_add(result.call.ms);
        self.tokens = self.tokens.saturating_add(result.call.tokens);
        self.usage = self.usage.plus(result.call.usage);
        if self.failure.is_none() {
            self.failure = result.call.failure.clone();
        }
    }

    fn to_json(&self) -> serde_json::Value {
        json!({
            "perguntas": self.questions,
            "decididas_por_cache": self.decided_by_cache,
            "ms": self.ms,
            "tokens": self.tokens,
            "usage": self.usage.to_json(),
            "failure": self.failure,
        })
    }
}

fn stage_decisions(
    result: &GuardResult,
    stage: &str,
    round: Option<u32>,
    tool: Option<&str>,
) -> Vec<serde_json::Value> {
    let mut entries = Vec::new();
    for decision in result.decisions.values() {
        let mut value = json!({
            "gate": decision.id,
            "estagio": stage,
            "escolha": decision.choice,
            "origem": decision.origin.as_text(),
            "confianca": decision.confidence,
            "margem": decision.margin,
            "reason": decision.reason,
            "ms": decision.ms,
            "tokens": decision.tokens,
            "escolha_do_jev": result.raw.get(&decision.id).and_then(|response| response.choice.clone()),
        });
        if let Some(round) = round {
            value["round"] = json!(round);
        }
        if let Some(tool) = tool {
            value["ferramenta"] = json!(tool);
        }
        entries.push(value);
    }
    entries
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TurnTarget {
    org: OrgId,
    conversation: ConversationId,
    turn: TurnId,
    adapter_turn: Option<TurnId>,
}

#[derive(Clone)]
pub struct TurnEngine {
    store: Arc<Store>,
    config: Arc<ConfigHot>,
    limiter: Arc<Limiter>,
    provider: Arc<dyn LlmProvider>,
    providers: Option<Arc<Providers>>,
    tools: Arc<dyn ToolRegistry>,
    http_tools: Arc<HttpToolRegistry>,
    search: Option<Arc<dyn KnowledgeSearcher>>,
    products: Option<Arc<dyn ProductSearcher>>,
    options: TurnOptions,
    metrics: MetricsTurn,
    default_model: String,
    cancellation: Option<Cancellation>,
    summarizer: Arc<Resumidor>,
    jev: Option<Arc<dyn GateEvaluator>>,
    handoff: HandoffGuidance,
    files: Option<poph_files::FileConfig>,
    flows: Option<AdjustmentsFlow>,
    g9_metrics: MetricsG9,
    vision: VisionMode,
}

impl TurnEngine {
    pub fn with_http_tools(mut self, registry: HttpToolRegistry) -> Self {
        self.http_tools = Arc::new(registry);
        self
    }

    pub fn new(
        store: Arc<Store>,
        config: ConfigHot,
        limiter: Arc<Limiter>,
        provider: Arc<dyn LlmProvider>,
        options: TurnOptions,
        metrics: MetricsTurn,
    ) -> Self {
        let summarizer = Arc::new(Resumidor::new(
            Arc::clone(&store),
            Arc::clone(&provider),
            Arc::clone(&limiter),
            SummaryOptions::default(),
        ));
        Self {
            store,
            config: Arc::new(config),
            limiter,
            provider,
            providers: None,
            tools: Arc::new(NoTools),
            http_tools: Arc::default(),
            search: None,
            products: None,
            options,
            metrics,
            default_model: LlmConfig::default().model,
            cancellation: None,
            summarizer,
            jev: None,
            handoff: HandoffGuidance::default(),
            files: None,
            flows: None,
            g9_metrics: MetricsG9::own(),
            vision: VisionMode::Auto,
        }
    }

    pub fn with_summary(mut self, options: SummaryOptions) -> Self {
        self.summarizer = Arc::new(Resumidor::new(
            Arc::clone(&self.store),
            Arc::clone(&self.provider),
            Arc::clone(&self.limiter),
            options,
        ));
        self
    }

    pub async fn wait_for_summaries(&self, limit: Duration) -> bool {
        self.summarizer.wait_ocioso(limit).await
    }

    pub fn with_cancellation(mut self, cancellation: Cancellation) -> Self {
        self.cancellation = Some(cancellation);
        self
    }

    pub fn with_default_model(mut self, model: impl Into<String>) -> Self {
        let model = model.into();
        if !model.trim().is_empty() {
            self.default_model = model;
        }
        self
    }

    pub fn with_providers(mut self, providers: Arc<Providers>) -> Self {
        self.providers = Some(providers);
        self
    }

    pub fn with_jev(mut self, evaluator: Arc<dyn GateEvaluator>) -> Self {
        self.jev = Some(evaluator);
        self
    }

    pub fn with_handoff(mut self, guidance: HandoffGuidance) -> Self {
        self.handoff = guidance;
        self
    }

    pub fn with_tools(mut self, registration: Arc<dyn ToolRegistry>) -> Self {
        self.tools = registration;
        self
    }

    pub fn with_search(mut self, search: Arc<dyn KnowledgeSearcher>) -> Self {
        self.search = Some(search);
        self
    }

    pub fn with_products(mut self, products: Arc<dyn ProductSearcher>) -> Self {
        self.products = Some(products);
        self
    }

    pub fn with_files(mut self, files: poph_files::FileConfig) -> Self {
        self.files = Some(files);
        self
    }

    pub fn with_vision(mut self, vision: VisionMode) -> Self {
        self.vision = vision;
        self
    }

    pub fn with_flows(mut self, config: &poph_types::FlowsConfig) -> Self {
        self.flows = Some(AdjustmentsFlow::of_config(config));
        self
    }

    pub fn with_flow_cache(mut self, cache: Arc<poph_flows::cache::RevisionCache>) -> Self {
        let Some(settings) = self.flows.take() else {
            return self;
        };
        self.flows = Some(settings.with_cache(cache));
        self
    }

    pub fn with_g9_metrics(mut self, metrics: MetricsG9) -> Self {
        self.g9_metrics = metrics;
        self
    }

    pub fn hot_config(&self) -> &Arc<ConfigHot> {
        &self.config
    }

    pub fn store(&self) -> &Arc<Store> {
        &self.store
    }

    pub fn metrics(&self) -> &MetricsTurn {
        &self.metrics
    }

    pub fn options(&self) -> &TurnOptions {
        &self.options
    }

    fn store_reply(
        &self,
        org: OrgId,
        fresh: NewMessage,
        delivery: TurnDelivery,
    ) -> TransitionOutcome<()> {
        if delivery == TurnDelivery::WithoutOutbox {
            self.store.messages().write(org, fresh)?;
            return Ok(());
        }
        let conversation_id = fresh.conversation_id;
        let text = fresh.text.clone();
        let turn_id = fresh.turn_id.ok_or_else(|| {
            AgentError::Internal("outbox reply without a turn identifier".to_owned())
        })?;
        self.store.messages().write_with_output(
            org,
            fresh,
            NewOutboxItem {
                conversation_id,
                turn_id,
                seq: 0,
                kind: "text".to_owned(),
                content_json: json!({ "text": text }).to_string(),
            },
        )?;
        Ok(())
    }

    pub async fn run(
        &self,
        input: TurnInput,
        observer: &mut dyn TurnObserver,
    ) -> TransitionOutcome<TurnSummary> {
        let started_at = Instant::now();
        let org = input.org;
        let conversation_id = input.conversation;
        let cancellation = input.cancellation.clone();

        let conversation = self.store.conversations().get(org, conversation_id)?;
        let agent_id = conversation.agent_id;
        if conversation.channel == "site" {
            return Err(AgentError::Internal(
                "the site conversation requires its own execution".to_owned(),
            ));
        }
        if self.store.agents().is_reserved(org, agent_id)? {
            let reason = format!(
                "reserved agent ({agent_id}): a channel without an assistant does not open a turn"
            );
            return self.finish_skipped(org, conversation_id, Some(agent_id), reason, started_at);
        }
        if self
            .cancellation
            .as_ref()
            .is_some_and(Cancellation::cancelled)
        {
            cancellation.cancel();
        }

        let hot_agent = match self.config.load_verify(org, agent_id) {
            Ok(hot_agent) => hot_agent,
            Err(AgentError::Domain(DomainError::AgentInactive { status, .. }))
            | Err(AgentError::Store(poph_store::StoreError::Domain(
                DomainError::AgentInactive { status, .. },
            ))) => {
                let reason =
                    format!("inactive agent ({status}): message recorded and not answered");
                return self.finish_skipped(
                    org,
                    conversation_id,
                    Some(agent_id),
                    reason,
                    started_at,
                );
            }
            Err(error) => return Err(error),
        };

        if conversation.status != poph_store::ConversationStatus::Open
            && conversation.channel != client_tools::CHANNEL_ASSISTANT
        {
            let reason = format!(
                "conversation {} ({}): the agent does not answer until the conversation is reopened",
                conversation_id,
                conversation.status.as_text()
            );
            return self.finish_skipped(org, conversation_id, Some(agent_id), reason, started_at);
        }

        if let Some(integration) = conversation.integration_id {
            let situation = self.store.channel_integration(org, integration)?;
            let active = situation
                .as_ref()
                .is_some_and(|channel| channel.status == "active");
            if !active {
                let reason = match situation {
                    Some(channel) => format!(
                        "channel integration ({}): message recorded and not answered",
                        channel.status
                    ),
                    None => "channel integration not found: message recorded and not answered"
                        .to_owned(),
                };
                return self.finish_skipped(
                    org,
                    conversation_id,
                    Some(agent_id),
                    reason,
                    started_at,
                );
            }
        }

        let trigger = match self
            .store
            .messages()
            .get(org, conversation_id, input.message)
        {
            Ok(message) => message,
            Err(error) if error.is_not_found() => {
                let reason = format!(
                    "message {} does not exist in conversation {}",
                    input.message, conversation_id
                );
                return self.finish_skipped(
                    org,
                    conversation_id,
                    Some(agent_id),
                    reason,
                    started_at,
                );
            }
            Err(error) => return Err(error.into()),
        };

        let flow_preparation = self.flows.as_ref().and_then(|settings| {
            flow::prepare(settings, &self.store, org, conversation_id, agent_id)
        });
        let g9_flows: Vec<poph_jev::JevFlow> = flow_preparation
            .as_ref()
            .filter(|prepared| prepared.active.is_none())
            .map(|prepared| prepared.released.clone())
            .unwrap_or_default();
        let g9_flows = (!g9_flows.is_empty()).then_some(g9_flows);
        let g9_flows = g9_flows.as_deref();

        let mut recent_messages = self.read_recent_messages(org, conversation_id)?;
        Self::order_late_arrivals(&self.store, org, &mut recent_messages)?;
        let (situation, group) = analyze_group(&recent_messages, input.message);
        let can_end = group.len() == 1;
        let queue_ms = queue_delay(self.store.now(), trigger.created_at);
        match situation {
            Situation::NoNewMessages => {
                let reason = "no new message to answer".to_owned();
                return self.finish_skipped(
                    org,
                    conversation_id,
                    Some(agent_id),
                    reason,
                    started_at,
                );
            }
            Situation::AlreadyAnswered => {
                let reason =
                    "message already answered by an earlier turn (redelivery or resumption)"
                        .to_owned();
                return self.finish_skipped(
                    org,
                    conversation_id,
                    Some(agent_id),
                    reason,
                    started_at,
                );
            }
            Situation::Process => {}
        }
        let group_ids: Vec<MessageId> = group.iter().map(|message| message.id).collect();

        let turn = self.store.turns().start_with_messages(
            org,
            conversation_id,
            Some(agent_id),
            &group_ids,
        )?;
        self.metrics.turns_started.increment(1);
        observer.event(TurnEvent::Started {
            turn: turn.id,
            agent: agent_id,
            conversation: conversation_id,
        });
        let _client_turn = client_tools::begin_turn(turn.id);

        let slot = match self
            .limiter
            .acquire_turn(org, agent_id, self.options.slot_wait)
            .await
        {
            Ok(slot) => slot,
            Err(error) => {
                return self.fail(
                    org,
                    turn.id,
                    &self.selected_model(&hot_agent),
                    group_ids,
                    started_at,
                    queue_ms,
                    0,
                    None,
                    format!("no slot for the turn: {error}"),
                    FailureClass::NoSlot,
                    None,
                    observer,
                );
            }
        };

        let (image_mode, image_retry_allowed) =
            if message_content::has_image_candidates(&self.store, org, &recent_messages) {
                self.vision_render_mode(&hot_agent).await
            } else {
                (ImageMode::Send, false)
            };
        let render_options =
            RenderOptions::prompt(hot_agent.locale, self.files.as_ref(), image_mode);
        let rendered =
            message_content::render_messages(&self.store, org, &recent_messages, &render_options);
        let rendered_index: HashMap<MessageId, usize> = recent_messages
            .iter()
            .enumerate()
            .map(|(index, message)| (message.id, index))
            .collect();
        let effective_of = |message: &StoredMessage| -> String {
            rendered_index
                .get(&message.id)
                .and_then(|&index| rendered.get(index))
                .map(|item| item.plain_text.clone())
                .unwrap_or_else(|| message.text.clone())
        };

        let guard_overrides = GuardOverrides::from_json(&hot_agent.agent.jev_json);
        let risky_only = guard_overrides
            .as_ref()
            .is_some_and(|overrides| overrides.risky_only);
        let turns = tool_history::conversation_turns(&self.store, org, conversation_id);
        let current_customer_message = group
            .iter()
            .filter(|message| message.role == Role::User)
            .map(effective_of)
            .collect::<Vec<_>>()
            .join("\n");
        let group_start = recent_messages.len().saturating_sub(group.len());
        let previous_customer_message = recent_messages[..group_start]
            .iter()
            .rev()
            .find(|message| message.role == Role::User && message.direction == Direction::Inbound)
            .map(effective_of);
        let risk = risk::classify_turn(
            &current_customer_message,
            previous_customer_message.as_deref(),
            &tool_history::tool_results(&turns),
        );

        let guard_base = guard_overrides
            .as_ref()
            .filter(|overrides| !overrides.flags.none_enabled())
            .and_then(|_| self.guard_base_state(org, &hot_agent, &recent_messages, &conversation));
        let guard_run = GuardRun {
            overrides: guard_overrides.clone().unwrap_or_default(),
            base: guard_base.clone(),
            risky_only,
            risky: AtomicBool::new(risk.risky),
            locale: hot_agent.locale,
        };
        let pre_guard_future = guard_overrides.as_ref().and_then(|overrides| {
            if overrides.risky_only && !risk.risky {
                return None;
            }
            self.start_guards(guard_base.clone(), overrides, GuardStage::PreModel)
        });
        let mut guard_trace = GuardTrace::default();

        let assembly_started_at = Instant::now();
        let group_texts: Vec<String> = group.iter().map(effective_of).collect();
        let query = group_query(&group_texts);
        let search_future = self.start_search(org, agent_id, query.clone(), &hot_agent);
        let jev_future = self.start_jev(org, &hot_agent, &recent_messages, &conversation, g9_flows);
        let limit = hot_agent
            .agent
            .max_context_messages
            .clamp(1, self.options.message_read_limit.max(1));
        let texts: Vec<String> = rendered.iter().map(|item| item.text.clone()).collect();
        let extras: Vec<u64> = rendered
            .iter()
            .map(|item| item.image_count as u64 * message_content::IMAGE_TOKENS_ESTIMATE)
            .collect();
        let conversation_summary = summary::Summary::decode(conversation.summary.as_deref());
        let history_assembly = summary::build_with_content(
            &recent_messages,
            &texts,
            &extras,
            &conversation_summary,
            u64::from(hot_agent.agent.max_context_tokens),
            limit,
        );
        let mut history: Vec<Message> = Vec::new();
        let available = u64::from(hot_agent.agent.max_context_tokens)
            .saturating_sub(history_assembly.tokens_estimate);
        let mut rebuilt = tool_history::plan(&turns, &history_assembly.messages, available);
        for (position, message) in history_assembly.messages.iter().enumerate() {
            if let Some(exchange) = rebuilt.before(message) {
                history.extend(exchange);
            }
            let text = history_assembly
                .texts
                .get(position)
                .cloned()
                .unwrap_or_else(|| message.text.clone());
            let images = rendered_index
                .get(&message.id)
                .and_then(|&index| rendered.get(index))
                .map(|item| item.images.clone())
                .unwrap_or_default();
            let item = match message.role {
                Role::User => {
                    let mut parts: Vec<Part> = Vec::new();
                    if !(text.trim().is_empty() && !images.is_empty()) {
                        parts.push(Part::Text(text.clone()));
                    }
                    parts.extend(images);
                    if parts.is_empty() {
                        parts.push(Part::Text(text));
                    }
                    Some(Message::User(parts))
                }
                Role::Assistant => Some(Message::Assistant {
                    text,
                    calls: Vec::new(),
                }),
                Role::Tool | Role::System => None,
            };
            if let Some(item) = item {
                history.push(item);
            }
        }
        let main_flow = async {
            match (search_future, jev_future) {
                (Some(search), Some(jev)) => match futures::future::select(search, jev).await {
                    futures::future::Either::Left((result, pending_jev)) => {
                        (Some(result), Some(pending_jev.await))
                    }
                    futures::future::Either::Right((jev, pending_search)) => {
                        let skips_search = jev.reliable_choice(IdGate::G3) == Some(G3_NOTHING)
                            || (can_end && jev.reliable_choice(IdGate::G8) == Some(G8_ENDED));
                        if skips_search {
                            (None, Some(jev))
                        } else {
                            (Some(pending_search.await), Some(jev))
                        }
                    }
                },
                (Some(search), None) => (Some(search.await), None),
                (None, Some(jev)) => (None, Some(jev.await)),
                (None, None) => (None, None),
            }
        };
        let (pre_guard, (search_result, post_window_jev)) = match pre_guard_future {
            Some(future) => {
                let (result, pair) = futures::future::join(future, main_flow).await;
                (Some(result), pair)
            }
            None => (None, main_flow.await),
        };
        if let Some(result) = pre_guard {
            guard_trace.pre = Some(result);
        }
        let mut jev = post_window_jev;
        let blocked = guard_trace.pre.as_ref().and_then(blocked_guard);
        if let Some((id, attack)) = blocked {
            let reply_text = guard_trace.safe_reply(&guard_run);
            guard_trace.block = Some(json!({
                "estagio": "pre_model",
                "gate": id.as_text(),
                "escolha": attack,
                "resposta": reply_text,
            }));
            return self.send_guard_block(
                TurnTarget {
                    org,
                    conversation: conversation_id,
                    turn: turn.id,
                    adapter_turn: input.adapter_turn,
                },
                &hot_agent,
                &jev,
                &guard_trace,
                &reply_text,
                group_ids,
                (
                    queue_ms,
                    u64::try_from(assembly_started_at.elapsed().as_millis()).unwrap_or(u64::MAX),
                ),
                started_at,
                observer,
            );
        }
        let g3_nothing = jev
            .as_ref()
            .and_then(|result| result.reliable_choice(IdGate::G3))
            == Some(G3_NOTHING);
        let mut chunks = match search_result {
            Some(Ok(chunks)) => chunks,
            Some(Err(error)) => {
                tracing::warn!(error = %error, "knowledge base search failed; the turn continues without passages");
                self.metrics.search_failures.increment(1);
                Vec::new()
            }
            None => Vec::new(),
        };
        if g3_nothing {
            if !chunks.is_empty() {
                tracing::debug!(
                    discarded = chunks.len(),
                    "G3 classified the message as nothing; passages discarded"
                );
            }
            chunks.clear();
            self.metrics.searches_puladas_g3.increment(1);
        }
        if let Some(jev) = &jev
            && (jev.failed() || !jev.decisions.is_empty())
        {
            tracing::debug!(
                failure = ?jev.call.failure,
                decisions = ?jev.summary(),
                "Jev of the turn"
            );
        }

        if jev
            .as_ref()
            .and_then(|result| result.reliable_choice(IdGate::G1))
            == Some(G1_TRANSFER)
        {
            let jev_result = jev.expect("the transfer only exists with the Jev result");
            return self
                .transfer_to_human(
                    TurnTarget {
                        org,
                        conversation: conversation_id,
                        turn: turn.id,
                        adapter_turn: input.adapter_turn,
                    },
                    &hot_agent,
                    &recent_messages,
                    &conversation,
                    &jev_result,
                    IdGate::G1,
                    group_ids,
                    (
                        queue_ms,
                        u64::try_from(assembly_started_at.elapsed().as_millis())
                            .unwrap_or(u64::MAX),
                    ),
                    started_at,
                    input.delivery,
                    observer,
                )
                .await;
        }
        let g7_action = poph_jev::g7_action_from_agent(&hot_agent.agent.jev_json);
        if jev
            .as_ref()
            .and_then(|result| result.reliable_choice(IdGate::G7))
            .is_some_and(poph_jev::g7_requests_action)
        {
            let jev_result = jev.as_ref().expect("G7 only decides with the Jev result");
            self.metrics.g7_detectados.increment(1);
            tracing::warn!(
                conversation_id = %conversation_id,
                classification = jev
                    .as_ref()
                    .and_then(|result| result.reliable_choice(IdGate::G7))
                    .unwrap_or("—"),
                action = g7_action.as_text(),
                "G7: message classified as injection or abuse"
            );
            match g7_action {
                G7Action::Record => {}
                G7Action::DefaultReply => {
                    return self.send_g7_reply(
                        TurnTarget {
                            org,
                            conversation: conversation_id,
                            turn: turn.id,
                            adapter_turn: input.adapter_turn,
                        },
                        &hot_agent,
                        jev_result,
                        group_ids,
                        (
                            queue_ms,
                            u64::try_from(assembly_started_at.elapsed().as_millis())
                                .unwrap_or(u64::MAX),
                        ),
                        started_at,
                        input.delivery,
                        observer,
                    );
                }
                G7Action::Transfer => {
                    self.metrics.g7_transfer.increment(1);
                    return self
                        .transfer_to_human(
                            TurnTarget {
                                org,
                                conversation: conversation_id,
                                turn: turn.id,
                                adapter_turn: input.adapter_turn,
                            },
                            &hot_agent,
                            &recent_messages,
                            &conversation,
                            jev_result,
                            IdGate::G7,
                            group_ids,
                            (
                                queue_ms,
                                u64::try_from(assembly_started_at.elapsed().as_millis())
                                    .unwrap_or(u64::MAX),
                            ),
                            started_at,
                            input.delivery,
                            observer,
                        )
                        .await;
                }
            }
        }
        if can_end
            && jev
                .as_ref()
                .and_then(|result| result.reliable_choice(IdGate::G8))
                == Some(G8_ENDED)
        {
            let jev_result = jev.expect("the closing only exists with the Jev result");
            return self.handle_g8_farewell(
                TurnTarget {
                    org,
                    conversation: conversation_id,
                    turn: turn.id,
                    adapter_turn: input.adapter_turn,
                },
                &hot_agent,
                &jev_result,
                group_ids,
                (
                    queue_ms,
                    u64::try_from(assembly_started_at.elapsed().as_millis()).unwrap_or(u64::MAX),
                ),
                started_at,
                input.delivery,
                observer,
            );
        }
        let g5_product = self
            .g5_product(
                G5Context {
                    org,
                    conversation: &conversation,
                    hot_agent: &hot_agent,
                    recent_messages: &recent_messages,
                    query: query.as_str(),
                    g3_nothing,
                },
                &mut jev,
            )
            .await;
        if let Some(jev) = &jev
            && jev.decision(IdGate::G5).is_some()
        {
            tracing::debug!(
                decision = ?jev.decision(IdGate::G5).map(|decision| decision.to_json()),
                "G5 of the turn"
            );
        }

        let g9_enabled = self.jev.is_some() && self.agent_gates(&hot_agent.agent).g9;
        let turn_flow = match self.flows.as_ref() {
            Some(settings) => flow::decide(
                settings,
                &self.store,
                org,
                flow_preparation.as_ref(),
                jev.as_ref(),
                g9_enabled,
                self.tools.tool(flow::NAME_TOOL_START).is_some()
                    && hot_agent.tool_enabled(flow::NAME_TOOL_START),
                hot_agent.locale,
            ),
            None => Default::default(),
        };
        self.record_g9_result(&turn_flow);

        if !chunks.is_empty() {
            self.metrics
                .passages_recovered
                .increment(chunks.len() as u64);
            observer.event(TurnEvent::Base {
                sources: chunks
                    .iter()
                    .map(|chunk| format!("{} ({})", chunk.title, chunk.group))
                    .collect(),
            });
        }
        let block = prompt::BlockVolatile {
            now_ms: self.store.now(),
            channel: &conversation.channel,
            status: conversation_status(conversation.status),
            conversation: &conversation.id.to_string(),
            summary: history_assembly.summary.as_deref(),
            passages: &chunks,
            catalog_of_products: !g3_nothing && hot_agent.tool_enabled(crate::products::NAME_TOOL),
            product_chosen: g5_product.as_ref(),
            flows: turn_flow.text.as_deref(),
            locale: hot_agent.locale,
        }
        .build();
        let messages = Prompt::new(hot_agent.markdown.clone())
            .with_volatile(block)
            .messages(history);
        let assembly_ms =
            u64::try_from(assembly_started_at.elapsed().as_millis()).unwrap_or(u64::MAX);

        let usage = UseTools::new();
        let calls = RecordCalls::new();
        if let Some(product) = &g5_product {
            usage.register_product(ProductUsed {
                product: product.product,
                name: product.name.clone(),
                price_cents: product.price_cents,
                price_text: product.price_text.clone(),
                unit: product.unit.clone(),
                conditions: product.conditions.clone(),
            });
            self.metrics.products_chosen_g5.increment(1);
        }
        let prepared = PreparedTurn {
            trigger_message_id: input.message,
            messages,
            usage: Arc::clone(&usage),
            calls: Arc::clone(&calls),
            skip_knowledge_and_products: g3_nothing,
            skip_product_search: g5_product.is_some(),
            active_flow: turn_flow.in_progress,
            flow_fallback: turn_flow.reservation,
        };
        let current_message = group_texts
            .iter()
            .map(|text| text.trim())
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        let history_start = recent_messages.len().saturating_sub(group.len());
        let history_texts: Vec<String> = recent_messages[..history_start]
            .iter()
            .map(effective_of)
            .collect();
        let history: Vec<HistoryMessage<'_>> = recent_messages[..history_start]
            .iter()
            .zip(history_texts.iter())
            .map(|(message, text)| HistoryMessage {
                from_customer: message.role == Role::User
                    && message.direction == Direction::Inbound,
                text: text.as_str(),
            })
            .collect();
        let run_model_loop = self.run_model_loop(
            TurnTarget {
                org,
                conversation: conversation_id,
                turn: turn.id,
                adapter_turn: input.adapter_turn,
            },
            &hot_agent,
            prepared,
            &conversation.channel,
            &guard_run,
            &cancellation,
            observer,
            started_at,
            &mut guard_trace,
            input.caller.as_ref(),
            &current_message,
            &history,
            image_retry_allowed,
        );
        let (mut reply, final_conversation) =
            match tokio::time::timeout(self.options.turn_timeout, run_model_loop).await {
                Ok(Ok(pair)) => pair,
                Ok(Err(error)) => {
                    let text = if error == LlmError::Cancelled {
                        "cancelled".to_owned()
                    } else {
                        format!("provider error: {error}")
                    };
                    return self.fail(
                        org,
                        turn.id,
                        &self.selected_model(&hot_agent),
                        group_ids,
                        started_at,
                        queue_ms,
                        assembly_ms,
                        None,
                        text,
                        llm_error_class(&error),
                        Some(&calls),
                        observer,
                    );
                }
                Err(_) => {
                    let text = format!(
                        "turn maximum time exhausted ({} s)",
                        self.options.turn_timeout.as_secs()
                    );
                    return self.fail(
                        org,
                        turn.id,
                        &self.selected_model(&hot_agent),
                        group_ids,
                        started_at,
                        queue_ms,
                        assembly_ms,
                        None,
                        text,
                        FailureClass::Model,
                        Some(&calls),
                        observer,
                    );
                }
            };
        drop(slot);

        let guard_model = self.selected_model(&hot_agent);
        self.review_guard_reply(
            org,
            &hot_agent,
            &guard_run,
            &final_conversation,
            &calls,
            &guard_model,
            &cancellation,
            &mut reply,
            &mut guard_trace,
        )
        .await;

        let review = self
            .review_g6(
                G6Context {
                    org,
                    hot_agent: &hot_agent,
                    recent_messages: &recent_messages,
                    conversation: &conversation,
                    messages: &final_conversation,
                    products: usage.products(),
                    model: self.selected_model(&hot_agent),
                    cancellation: cancellation.clone(),
                },
                &mut reply,
                &mut jev,
            )
            .await;

        let customer_messages: Vec<String> = group
            .iter()
            .filter(|message| message.role == Role::User)
            .map(effective_of)
            .collect();
        let mut tool_outputs = tool_history::tool_results(&turns);
        tool_outputs.extend(calls.calls().into_iter().map(|call| call.result));
        let stated_name = security::stated_customer_name(&customer_messages);
        let redaction = RedactionContext {
            customer_messages: &customer_messages,
            tool_outputs: &tool_outputs,
            sensitive_fields: &guard_run.overrides.sensitive_fields,
            trusted_id_prefixes: &guard_run.overrides.trusted_id_prefixes,
            stated_customer_name: stated_name.as_deref(),
            locale: hot_agent.locale,
        };
        let redacted = security::redact_reply(&reply.text, &redaction);
        if redacted != reply.text {
            reply.text = redacted;
            guard_trace.redactions = guard_trace.redactions.saturating_add(1);
            self.metrics.reply_redactions.increment(1);
        }

        let timings = TurnTimings {
            queue_ms,
            assembly_ms,
            first_text_ms: reply.first_text_ms,
            total_ms: u64::try_from(started_at.elapsed().as_millis()).unwrap_or(u64::MAX),
            tool_rounds: reply.rounds,
        };

        let text = reply.text.trim().to_owned();
        if !text.is_empty() {
            self.store_reply(
                org,
                NewMessage {
                    conversation_id,
                    direction: Direction::Outbound,
                    role: Role::Assistant,
                    text: text.clone(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: Some(turn.id),
                    origin: poph_store::Origin::Agent,
                    author_name: None,
                },
                input.delivery,
            )?;
            self.metrics.responses_stored.increment(1);
        }
        self.store
            .conversations()
            .touch(org, conversation_id, self.store.now())?;
        if let Some(tool) = reply.terminal_tool.as_deref() {
            self.close_for_terminal_tool(org, conversation_id, &hot_agent, tool, observer)?;
        }

        let model = self.selected_model(&hot_agent);
        let jev_json = build_jev_record(&jev, &guard_trace, &review, &turn_flow.outcome_record);
        let end = TurnFinalization {
            state: Some(TurnState::Completed),
            jev_json,
            times_json: Some(timings_json(&timings, &model, reply.reason.as_ref())),
            passages_json: Some(retrieved_json(&chunks, &usage.products())),
            tools_json: Some(record_turn(&reply.tools, &calls)),
            input_tokens: Some(u32::try_from(reply.usage.input).unwrap_or(u32::MAX)),
            output_tokens: Some(u32::try_from(reply.usage.output).unwrap_or(u32::MAX)),
            ..TurnFinalization::default()
        };
        self.store.turns().finalise(org, turn.id, end)?;
        self.metrics.turns_finished.increment(1);
        self.metrics.tokens_entry.increment(reply.usage.input);
        self.metrics.tokens_output.increment(reply.usage.output);
        self.metrics
            .duration_turn_ms
            .observe(timings.total_ms as f64);
        if let Some(first) = timings.first_text_ms {
            self.metrics.first_text_ms.observe(first as f64);
        }
        observer.event(TurnEvent::End {
            state: TurnState::Completed.as_text().to_owned(),
            reason: reply.reason.as_ref().map(finish_reason_text),
        });

        self.summarizer
            .schedule(org, conversation_id, model.clone(), hot_agent.locale);

        Ok(TurnSummary {
            turn: turn.id,
            state: TurnState::Completed,
            text,
            messages: group_ids,
            input_tokens: u32::try_from(reply.usage.input).unwrap_or(u32::MAX),
            output_tokens: u32::try_from(reply.usage.output).unwrap_or(u32::MAX),
            timings,
            model,
            end_reason: reply.reason.as_ref().map(finish_reason_text),
            error: None,
            model_failure: false,
            resources: reply
                .resources
                .into_iter()
                .take(assistant_tools::MAX_RESOURCES)
                .collect(),
            jev,
        })
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_model_loop(
        &self,
        target: TurnTarget,
        hot_agent: &HotAgent,
        prepared: PreparedTurn,
        channel: &str,
        guard: &GuardRun,
        cancellation: &Cancellation,
        observer: &mut dyn TurnObserver,
        started_at: Instant,
        trace: &mut GuardTrace,
        caller: Option<&assistant_tools::Caller>,
        current_message: &str,
        history: &[HistoryMessage<'_>],
        image_retry_allowed: bool,
    ) -> Result<(ModelReply, Vec<Message>), LlmError> {
        let max_rounds = hot_agent.agent.max_tool_rounds.max(1);
        let max_per_message = hot_agent.agent.max_tools_per_message.max(1);
        let runtime = RuntimeText::of(hot_agent.locale);
        let mut offered = tools::offered(self.tools.as_ref(), &hot_agent.tools, hot_agent.locale);
        offered.extend(hot_agent.tools.iter().filter_map(|name| {
            self.http_tools
                .tool(target.org, name)
                .map(|tool| tool.definition(name))
        }));
        let http_context = HttpToolContext {
            org_id: target.org,
            agent_id: hot_agent.agent.id,
            conversation_id: target.conversation,
            turn_id: target.adapter_turn.unwrap_or(target.turn),
            message_id: prepared.trigger_message_id,
        };
        let mut http_calls = HttpToolCalls::default();
        let mut terminal_done: HashMap<String, String> = HashMap::new();
        let mut after = None;
        loop {
            let page = Page { after, limit: 200 };
            let Ok(turns) = self
                .store
                .turns()
                .list(target.org, target.conversation, page)
            else {
                break;
            };
            let fetched = turns.len();
            after = turns.last().map(|turn| turn.id.as_uuid());
            for turn in &turns {
                if turn.id == target.turn {
                    continue;
                }
                let Ok(record) = serde_json::from_str::<serde_json::Value>(&turn.tools_json) else {
                    continue;
                };
                let Some(calls) = record.get("calls").and_then(serde_json::Value::as_array) else {
                    continue;
                };
                for call in calls {
                    if call.get("state").and_then(serde_json::Value::as_str) != Some("executed") {
                        continue;
                    }
                    let Some(name) = call.get("name").and_then(serde_json::Value::as_str) else {
                        continue;
                    };
                    if !self
                        .http_tools
                        .tool(target.org, name)
                        .is_some_and(|tool| tool.terminal())
                    {
                        continue;
                    }
                    let result = call
                        .get("result")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default();
                    terminal_done.insert(name.to_owned(), result.to_owned());
                }
            }
            if fetched < 200 {
                break;
            }
        }
        if prepared.skip_knowledge_and_products {
            offered.retain(|tool| !is_knowledge_or_product_tool(&tool.name));
        } else if prepared.skip_product_search {
            offered.retain(|tool| tool.name != crate::products::NAME_TOOL);
        }
        prepared.retain_flow_tools(&mut offered);
        transfer::amend_offered(&mut offered, hot_agent, channel);
        crate::library::attach_library(
            &mut offered,
            &self.store,
            target.org,
            hot_agent.agent.id,
            hot_agent.locale,
        );
        tools::offered_for_channel(&mut offered, channel);
        if !terminal_done.is_empty() {
            offered.retain(|tool| !terminal_done.contains_key(&tool.name));
        }
        let model = self.selected_model(hot_agent);
        let turn_provider = self.turn_provider(hot_agent)?;

        let usage = &prepared.usage;
        let turn_calls = &prepared.calls;
        let mut conversation = prepared.messages;
        let mut reply = ModelReply::default();
        let mut credit_blocked = false;
        let mut closing = false;
        let mut transfer_handed_off = false;
        let mut image_retry_used = false;
        for round in 0..=max_rounds {
            let list = if closing || round == max_rounds {
                Vec::new()
            } else {
                offered.clone()
            };
            let provider_slot = self
                .limiter
                .acquire_provider(turn_provider.name(), self.options.slot_wait)
                .await
                .map_err(provider_slot_error)?;

            let mut flow = loop {
                let mut request = Request::new(target.org, conversation.clone());
                request.tools = list.clone();
                request.model = Some(model.clone());
                request.cancellation = cancellation.clone();
                request.temperature = hot_agent.agent.temperature.map(|value| value as f32);
                request.max_tokens = hot_agent
                    .agent
                    .max_output_tokens
                    .and_then(|value| u32::try_from(value).ok());
                match turn_provider.client().stream(request).await {
                    Ok(flow) => break flow,
                    Err(error) => {
                        let retry = image_retry_allowed
                            && !image_retry_used
                            && poph_core::llm::is_image_refusal(&error)
                            && poph_core::llm::replace_images_with_notice(
                                &mut conversation,
                                runtime.vision_image_unavailable,
                            );
                        if retry {
                            image_retry_used = true;
                            tracing::warn!(
                                error = %error,
                                "provider refused the image; retrying once without it"
                            );
                            continue;
                        }
                        return Err(error);
                    }
                }
            };
            let mut round_text = String::new();
            let mut calls: Vec<ToolCall> = Vec::new();
            while let Some(event) = self.next_event(&mut flow, cancellation).await? {
                match event? {
                    LlmEvent::Text(chunk) => {
                        if reply.first_text_ms.is_none() {
                            reply.first_text_ms = Some(
                                u64::try_from(started_at.elapsed().as_millis()).unwrap_or(u64::MAX),
                            );
                        }
                        round_text.push_str(&chunk);
                        observer.event(TurnEvent::Text(chunk));
                    }
                    LlmEvent::Tool(call) => calls.push(call),
                    LlmEvent::Usage(usage) => reply.usage = add_usage(reply.usage, usage),
                    LlmEvent::End(reason) => reply.reason = Some(reason),
                }
            }
            drop(provider_slot);
            reply.text.push_str(&round_text);

            if calls.is_empty() {
                break;
            }
            if closing {
                conversation.push(Message::Assistant {
                    text: round_text,
                    calls,
                });
                break;
            }
            reply.rounds += 1;
            conversation.push(Message::Assistant {
                text: round_text,
                calls: calls.clone(),
            });
            let mut terminal_in_round = None;
            for (index, call) in calls.iter().enumerate() {
                let http_tool = self.http_tools.tool(target.org, &call.name);
                let audit_arguments = if http_tool.is_some() {
                    &serde_json::Value::Null
                } else {
                    &call.arguments
                };
                if index >= max_per_message as usize {
                    let content =
                        format!("error: {}", runtime.call_limit_per_message(max_per_message));
                    turn_calls.register(
                        &call.name,
                        round,
                        Outcome::Refused(REASON_LIMIT_OF_CALLS),
                        Duration::ZERO,
                        audit_arguments,
                        &content,
                    );
                    conversation.push(Message::TransitionOutcome {
                        id: call.id.clone(),
                        content,
                    });
                    continue;
                }
                observer.event(TurnEvent::Tool {
                    name: call.name.clone(),
                    round,
                });
                reply.tools.push(call.name.clone());
                let call_started_at = Instant::now();
                let mut client_cancelled = false;
                let transfer_was_transferred = call.name == transfer::NAME_TOOL
                    && self
                        .store
                        .conversations()
                        .get(target.org, target.conversation)
                        .map(|conversation| {
                            conversation.status == poph_store::ConversationStatus::Transferred
                        })
                        .unwrap_or(false);
                let action_decision = security::guard_action(
                    current_message,
                    history,
                    &call.name,
                    &call.arguments,
                    &guard.overrides.action_tools,
                    hot_agent.locale,
                );
                let outcome = if let ActionDecision::Block(reason) = action_decision {
                    trace.actions.push(ActionBlock {
                        tool: call.name.clone(),
                        round,
                        reason: reason.to_owned(),
                    });
                    self.metrics.action_guard_blocks.increment(1);
                    tracing::warn!(
                        tool = %call.name,
                        "deterministic action guard blocked the tool call"
                    );
                    ToolOutcome::rejected(
                        REASON_EXPLICIT_REQUEST_REQUIRED,
                        format!("error: {reason}"),
                    )
                } else if credit_blocked && call.name == CREDIT_TOOL {
                    ToolOutcome::rejected(
                        REASON_OUTSIDE_DO_TURN,
                        format!("error: {}", runtime.credit_blocked_text),
                    )
                } else if prepared.skip_knowledge_and_products
                    && is_knowledge_or_product_tool(&call.name)
                {
                    ToolOutcome::rejected(
                        REASON_OUTSIDE_DO_TURN,
                        format!("error: {}", runtime.tool_not_part_of_turn(&call.name)),
                    )
                } else if call.name == flow_tools::NAME_START && !prepared.flow_fallback {
                    ToolOutcome::rejected(
                        REASON_OUTSIDE_DO_TURN,
                        format!("error: {}", runtime.flow_start_not_model_decision_text),
                    )
                } else if prepared.skip_product_search && call.name == crate::products::NAME_TOOL {
                    ToolOutcome::rejected(
                        REASON_OUTSIDE_DO_TURN,
                        format!("error: {}", runtime.catalog_already_queried_text),
                    )
                } else if client_tools::is_client_tool(&call.name) {
                    let (outcome, cancelled) = self
                        .execute_client_tool(
                            target.turn,
                            channel,
                            &call.name,
                            &call.arguments,
                            hot_agent.locale,
                            cancellation,
                            observer,
                        )
                        .await;
                    client_cancelled = cancelled;
                    outcome
                } else if assistant_tools::is_query(&call.name) {
                    let (outcome, resources) = self
                        .execute_assistant_query(
                            target,
                            caller,
                            channel,
                            &call.arguments,
                            hot_agent.locale,
                            observer,
                        )
                        .await;
                    reply.resources.extend(resources);
                    outcome
                } else if let Some(earlier) = terminal_done.get(&call.name)
                    && http_tool.is_some_and(|tool| tool.terminal())
                {
                    ToolOutcome::rejected(
                        REASON_ALREADY_DONE,
                        runtime.already_done_earlier(earlier),
                    )
                } else if let Some(tool) = http_tool
                    && round < max_rounds
                    && hot_agent.tool_enabled(&call.name)
                {
                    let run = ToolRun::start(observer, ToolCategory::Http);
                    let result = http_calls.execute(tool, http_context, call).await;
                    run.finish(http_tool_state(&result));
                    match result {
                        Ok(text) => ToolOutcome::Executed(text),
                        Err(error) => ToolOutcome::rejected(
                            tool_error_reason(&error, hot_agent.locale),
                            format!("error: {error}"),
                        ),
                    }
                } else {
                    self.execute_tool(target, hot_agent, usage, call, observer)
                        .await
                };
                let duration = call_started_at.elapsed();
                observer.tool_result(&call.name, outcome.for_record());
                let executed = matches!(outcome, ToolOutcome::Executed(_));
                let record = outcome.for_record();
                let raw = outcome.text().to_owned();
                let mut content = outcome.into_text();
                let mut quarantined = false;
                if executed
                    && !raw.trim().is_empty()
                    && self.check_tool_guards(guard, &call.name, &raw, trace).await
                {
                    content = quarantine_tool_output(&raw, hot_agent.locale);
                    quarantined = true;
                    credit_blocked = true;
                    self.metrics.guard_quarantines.increment(1);
                    tracing::warn!(
                        tool = %call.name,
                        "Stage 2 guard put the tool output in quarantine"
                    );
                }
                if executed && call.name == transfer::NAME_TOOL && !transfer_handed_off {
                    transfer_handed_off = true;
                    if !transfer_was_transferred {
                        observer.event(TurnEvent::Handoff {
                            department: transfer::destination_of(&hot_agent.agent),
                            risk_kind: None,
                            guidance: false,
                        });
                    }
                    offered.retain(|tool| tool.name != call.name);
                }
                if executed && http_tool.is_some_and(|tool| tool.terminal()) {
                    terminal_done.insert(call.name.clone(), content.clone());
                    terminal_in_round = Some(call.name.clone());
                    offered.retain(|tool| tool.name != call.name);
                }
                let http_result = http_tool.map(|tool| tool.audit_result(&call.name, &raw));
                let recorded = if quarantined {
                    content.as_str()
                } else {
                    http_result.as_deref().unwrap_or(raw.as_str())
                };
                turn_calls.register(
                    &call.name,
                    round,
                    record,
                    duration,
                    audit_arguments,
                    recorded,
                );
                conversation.push(Message::TransitionOutcome {
                    id: call.id.clone(),
                    content,
                });
                if client_cancelled {
                    return Err(LlmError::Cancelled);
                }
            }
            if let Some(tool) = terminal_in_round {
                reply.terminal_tool = Some(tool);
                closing = true;
            }
        }
        Ok((reply, conversation))
    }

    async fn check_tool_guards(
        &self,
        guard: &GuardRun,
        tool: &str,
        content: &str,
        trace: &mut GuardTrace,
    ) -> bool {
        if !guard.flag_enabled(GuardId::IndirectInjection) {
            return false;
        }
        if !guard.guards_allowed() {
            if !risk::text_has_signal(content) {
                return false;
            }
            guard.mark_risky();
        }
        let Some(evaluator) = self.jev.as_ref().map(Arc::clone) else {
            return false;
        };
        let Some(base) = &guard.base else {
            return false;
        };
        let mut state = base.clone();
        state.tool_output = Some(GuardToolOutput {
            name: tool.to_owned(),
            result: content.to_owned(),
        });
        let result = evaluator
            .evaluate_guards(state, GuardStage::PostTool, &guard.overrides)
            .await;
        let injected =
            result.reliable_choice(GuardId::IndirectInjection) == Some(INDIRECT_INJECTION);
        trace.tools.push(ToolGuardStep {
            tool: tool.to_owned(),
            result,
            quarantined: injected,
        });
        injected
    }

    fn start_search<'a>(
        &'a self,
        org: OrgId,
        agent: AgentId,
        query: String,
        hot_agent: &HotAgent,
    ) -> Option<crate::base_knowledge::SearchFuture<'a>> {
        let base = self.search.as_ref()?;
        if query.is_empty() {
            return None;
        }
        Some(base.search(
            org,
            agent,
            query,
            SearchParameters {
                top_k: usize::try_from(hot_agent.top_k).unwrap_or(3).max(1),
                cutoff: hot_agent.cutoff as f32,
            },
        ))
    }

    async fn g5_product(
        &self,
        context: G5Context<'_>,
        jev: &mut Option<JevResult>,
    ) -> Option<FoundProduct> {
        let G5Context {
            org,
            conversation,
            hot_agent,
            recent_messages,
            query,
            g3_nothing,
        } = context;
        let evaluator = Arc::clone(self.jev.as_ref()?);
        if g3_nothing
            || !self.agent_gates(&hot_agent.agent).g5
            || !hot_agent.tool_enabled(crate::products::NAME_TOOL)
        {
            return None;
        }
        let products = self.products.as_ref()?;
        if query.is_empty() {
            return None;
        }
        let parameters = ProductParameters {
            top_k: usize::try_from(hot_agent.top_k).unwrap_or(3).clamp(1, 10),
            cutoff: hot_agent.cutoff as f32,
        };
        let candidates = match products
            .search(org, hot_agent.agent.id, query.to_owned(), None, parameters)
            .await
        {
            Ok(candidates) => candidates,
            Err(error) => {
                tracing::warn!(
                    error = %error,
                    "G5: the product search failed; the turn continues as if without the gate"
                );
                return None;
            }
        };
        if candidates.is_empty() {
            return None;
        }
        let state_tools: Vec<poph_jev::ProductCandidate> =
            candidates.iter().map(g5_candidate).collect();
        let gates = self.agent_gates(&hot_agent.agent);
        let state = self
            .jev_state(org, hot_agent, recent_messages, conversation, gates, None)?
            .with_product_candidates(state_tools);
        let result = evaluator
            .evaluate(state, Some(poph_jev::GateOverrides::only(IdGate::G5)))
            .await;
        let choice = result.reliable_choice(IdGate::G5).map(str::to_owned);
        match jev {
            Some(current) => {
                current.decisions.extend(result.decisions);
                current.raw.extend(result.raw);
                current.call.questions += result.call.questions;
                current.call.ms = current.call.ms.saturating_add(result.call.ms);
                current.call.tokens = current.call.tokens.saturating_add(result.call.tokens);
                current.call.usage = current.call.usage.plus(result.call.usage);
                if current.call.failure.is_none() {
                    current.call.failure = result.call.failure;
                }
            }
            None => *jev = Some(result),
        }
        let choice = choice?;
        candidates
            .into_iter()
            .find(|product| product.product.to_string() == choice)
    }

    async fn review_g6(
        &self,
        context: G6Context<'_>,
        reply: &mut ModelReply,
        jev: &mut Option<JevResult>,
    ) -> G6Review {
        let G6Context {
            org,
            hot_agent,
            recent_messages,
            conversation,
            messages,
            products,
            model,
            cancellation,
        } = context;
        let mut review = G6Review::default();
        let Some(evaluator) = self.jev.as_ref().map(Arc::clone) else {
            return review;
        };
        if !self.agent_gates(&hot_agent.agent).g6 {
            return review;
        }
        if reply.text.trim().is_empty() || messages.is_empty() {
            return review;
        }

        let Some(choice) = self
            .review_text(
                org,
                hot_agent,
                recent_messages,
                conversation,
                &products,
                &reply.text,
                evaluator.as_ref(),
                jev,
            )
            .await
        else {
            return review;
        };
        review.choice = Some(choice.clone());
        review.confidence = jev
            .as_ref()
            .and_then(|result| result.decision(IdGate::G6))
            .map(|decision| decision.confidence)
            .unwrap_or(0.0);
        if choice == G6_APPROVED {
            return review;
        }

        self.metrics.reprovadas_g6.increment(1);
        let guidance = RuntimeText::of(hot_agent.locale).g6_guidance(&choice);
        let regenerated = match self
            .regenerate(
                org,
                hot_agent,
                messages,
                &reply.text,
                guidance,
                &model,
                &cancellation,
            )
            .await
        {
            Ok(regenerated) => regenerated,
            Err(error) => {
                tracing::warn!(
                    error = %error,
                    "G6: the regeneration failed; the turn continues with the original reply"
                );
                return review;
            }
        };
        reply.usage = add_usage(reply.usage, regenerated.usage);
        if regenerated.reason.is_some() {
            reply.reason = regenerated.reason;
        }
        let new = regenerated.text.trim().to_owned();
        if new.is_empty() {
            tracing::warn!(
                "G6: the regeneration came back empty; the turn continues with the original reply"
            );
            return review;
        }
        reply.text = new;
        review.did_regenerate = true;

        let second_choice = self
            .review_text(
                org,
                hot_agent,
                recent_messages,
                conversation,
                &products,
                &reply.text,
                evaluator.as_ref(),
                jev,
            )
            .await;
        review.second_choice = second_choice.clone();
        if second_choice.as_deref() == Some(G6_APPROVED) {
            return review;
        }
        if let Some(safe_reply) = poph_jev::safe_response_from_agent(&hot_agent.agent.jev_json) {
            reply.text = safe_reply;
            review.safe_reply = true;
            self.metrics.responses_safe_g6.increment(1);
        }
        review
    }

    #[allow(clippy::too_many_arguments)]
    async fn review_text(
        &self,
        org: OrgId,
        hot_agent: &HotAgent,
        recent_messages: &[StoredMessage],
        conversation: &poph_store::Conversation,
        products: &[ProductUsed],
        text: &str,
        evaluator: &dyn GateEvaluator,
        jev: &mut Option<JevResult>,
    ) -> Option<String> {
        let gates = self.agent_gates(&hot_agent.agent);
        let candidates: Vec<poph_jev::ProductCandidate> = products
            .iter()
            .map(|product| poph_jev::ProductCandidate {
                id: product.product.to_string(),
                name: product.name.clone(),
                detail: format!(
                    "{} {} · {}",
                    product.price_text, product.unit, product.conditions
                ),
            })
            .collect();
        let state = self
            .jev_state(org, hot_agent, recent_messages, conversation, gates, None)?
            .with_candidate_response(text)
            .with_product_candidates(candidates);
        let result = evaluator
            .evaluate(state, Some(GateOverrides::only(IdGate::G6)))
            .await;
        let choice = result.reliable_choice(IdGate::G6).map(str::to_owned);
        merge_jev_result(jev, result);
        self.metrics.revisions_g6.increment(1);
        choice
    }

    #[allow(clippy::too_many_arguments)]
    async fn regenerate(
        &self,
        org: OrgId,
        hot_agent: &HotAgent,
        messages: &[Message],
        draft: &str,
        guidance: &str,
        model: &str,
        cancellation: &Cancellation,
    ) -> Result<RegeneratedReply, LlmError> {
        let mut conversation = messages.to_vec();
        conversation.push(Message::Assistant {
            text: draft.to_owned(),
            calls: Vec::new(),
        });
        conversation.push(Message::User(vec![Part::Text(guidance.to_owned())]));
        let mut request = Request::new(org, conversation);
        request.model = Some(model.to_owned());
        request.cancellation = cancellation.clone();
        request.temperature = hot_agent.agent.temperature.map(|value| value as f32);
        request.max_tokens = hot_agent
            .agent
            .max_output_tokens
            .and_then(|value| u32::try_from(value).ok());
        let turn_provider = self.turn_provider(hot_agent)?;
        let _slot = self
            .limiter
            .acquire_provider(turn_provider.name(), self.options.slot_wait)
            .await
            .map_err(provider_slot_error)?;
        let mut flow = turn_provider.client().stream(request).await?;
        let mut regenerated = RegeneratedReply::default();
        while let Some(event) = self.next_event(&mut flow, cancellation).await? {
            match event? {
                LlmEvent::Text(chunk) => regenerated.text.push_str(&chunk),
                LlmEvent::Tool(_) => {}
                LlmEvent::Usage(usage) => regenerated.usage = add_usage(regenerated.usage, usage),
                LlmEvent::End(reason) => regenerated.reason = Some(reason),
            }
        }
        Ok(regenerated)
    }

    fn start_jev(
        &self,
        org: OrgId,
        hot_agent: &HotAgent,
        recent_messages: &[StoredMessage],
        conversation: &poph_store::Conversation,
        flows: Option<&[poph_jev::JevFlow]>,
    ) -> Option<futures::future::BoxFuture<'static, JevResult>> {
        let evaluator = Arc::clone(self.jev.as_ref()?);
        let override_config: Option<GateOverrides> =
            poph_jev::agent_overrides(&hot_agent.agent.jev_json);
        let gates: JevGates = evaluator.effective_gates(override_config);
        if JevEngine::none_enabled(gates) {
            return None;
        }
        let state = self.jev_state(org, hot_agent, recent_messages, conversation, gates, flows)?;
        Some(Box::pin(async move {
            evaluator.evaluate(state, override_config).await
        }))
    }

    fn guard_base_state(
        &self,
        org: OrgId,
        hot_agent: &HotAgent,
        recent_messages: &[StoredMessage],
        conversation: &poph_store::Conversation,
    ) -> Option<JevState> {
        self.jev_state(
            org,
            hot_agent,
            recent_messages,
            conversation,
            JevGates::default(),
            None,
        )
    }

    fn start_guards(
        &self,
        base: Option<JevState>,
        overrides: &GuardOverrides,
        stage: GuardStage,
    ) -> Option<futures::future::BoxFuture<'static, GuardResult>> {
        let evaluator = Arc::clone(self.jev.as_ref()?);
        let state = base?;
        let enabled = GuardId::ALL
            .iter()
            .any(|id| id.runs_at(stage) && overrides.flags.is_enabled(*id));
        if !enabled {
            return None;
        }
        let overrides = overrides.clone();
        Some(Box::pin(async move {
            evaluator.evaluate_guards(state, stage, &overrides).await
        }))
    }

    #[allow(clippy::too_many_arguments)]
    async fn review_guard_reply(
        &self,
        org: OrgId,
        hot_agent: &HotAgent,
        run: &GuardRun,
        messages: &[Message],
        calls: &RecordCalls,
        model: &str,
        cancellation: &Cancellation,
        reply: &mut ModelReply,
        trace: &mut GuardTrace,
    ) {
        let Some(evaluator) = self.jev.as_ref().map(Arc::clone) else {
            return;
        };
        let enabled = OUTPUT_GUARD_CHOICES.iter().any(|(id, _)| run.enabled(*id));
        if !enabled || reply.text.trim().is_empty() {
            return;
        }
        let Some(base) = &run.base else {
            return;
        };
        let quarantined: Vec<String> = trace
            .tools
            .iter()
            .filter(|step| step.quarantined)
            .map(|step| step.tool.clone())
            .collect();
        let state = guard_answer_state(base, hot_agent, run, &reply.text, calls, &quarantined);
        let first = evaluator
            .evaluate_guards(state, GuardStage::PostModel, &run.overrides)
            .await;
        let reproved = reproved_guards(&first);
        if reproved.is_empty() {
            trace.review = Some(GuardReview {
                first: Some(first),
                ..GuardReview::default()
            });
            return;
        }

        self.metrics.guard_regenerations.increment(1);
        let guidance = guard_guidance_text(&reproved, hot_agent.locale);
        let mut review = GuardReview {
            first: Some(first),
            reproved,
            ..GuardReview::default()
        };
        match self
            .regenerate(
                org,
                hot_agent,
                messages,
                &reply.text,
                &guidance,
                model,
                cancellation,
            )
            .await
        {
            Ok(regenerated) => {
                reply.usage = add_usage(reply.usage, regenerated.usage);
                if let Some(reason) = regenerated.reason {
                    reply.reason = Some(reason);
                }
                let text = regenerated.text.trim().to_owned();
                if text.is_empty() {
                    review.safe_reply = true;
                } else {
                    reply.text = text;
                    review.regenerated = true;
                    let state =
                        guard_answer_state(base, hot_agent, run, &reply.text, calls, &quarantined);
                    let second = evaluator
                        .evaluate_guards(state, GuardStage::PostModel, &run.overrides)
                        .await;
                    review.second_reproved = reproved_guards(&second);
                    review.second = Some(second);
                    if !review.second_reproved.is_empty() {
                        review.safe_reply = true;
                    }
                }
            }
            Err(error) => {
                tracing::warn!(
                    error = %error,
                    "guards: the regeneration failed; the reply goes to the safe reply"
                );
                review.safe_reply = true;
            }
        }
        if review.safe_reply {
            reply.text = trace.safe_reply(run);
            self.metrics.guard_safe_replies.increment(1);
        }
        trace.review = Some(review);
    }

    #[allow(clippy::too_many_arguments)]
    fn send_guard_block(
        &self,
        target: TurnTarget,
        hot_agent: &HotAgent,
        jev: &Option<JevResult>,
        trace: &GuardTrace,
        text: &str,
        group_ids: Vec<MessageId>,
        (queue_ms, assembly_ms): (u64, u64),
        started_at: Instant,
        observer: &mut dyn TurnObserver,
    ) -> TransitionOutcome<TurnSummary> {
        let org = target.org;
        let conversation_id = target.conversation;
        let turn = target.turn;

        self.store.messages().write_with_output(
            org,
            NewMessage {
                conversation_id,
                direction: Direction::Outbound,
                role: Role::Assistant,
                text: text.to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: Some(turn),
                origin: poph_store::Origin::Agent,
                author_name: None,
            },
            NewOutboxItem {
                conversation_id,
                turn_id: turn,
                seq: 0,
                kind: "text".to_owned(),
                content_json: json!({ "text": text }).to_string(),
            },
        )?;
        self.metrics.responses_stored.increment(1);
        self.metrics.guard_blocks.increment(1);
        self.store
            .conversations()
            .touch(org, conversation_id, self.store.now())?;

        let timings = TurnTimings {
            queue_ms,
            assembly_ms,
            first_text_ms: None,
            total_ms: u64::try_from(started_at.elapsed().as_millis()).unwrap_or(u64::MAX),
            tool_rounds: 0,
        };
        let model = self.selected_model(hot_agent);
        let reason = "message blocked by the guards before the text model".to_owned();
        self.store.turns().finalise(
            org,
            turn,
            TurnFinalization {
                state: Some(TurnState::Completed),
                jev_json: build_jev_record(jev, trace, &G6Review::default(), &None),
                times_json: Some(timings_json(&timings, &model, None)),
                ..TurnFinalization::default()
            },
        )?;
        self.metrics.turns_finished.increment(1);
        self.metrics
            .duration_turn_ms
            .observe(timings.total_ms as f64);
        tracing::warn!(
            conversation_id = %conversation_id,
            "Stage 1 guard blocked the message; safe reply without calling the model"
        );
        observer.event(TurnEvent::Text(text.to_owned()));
        observer.event(TurnEvent::End {
            state: TurnState::Completed.as_text().to_owned(),
            reason: Some(reason.clone()),
        });

        Ok(TurnSummary {
            turn,
            state: TurnState::Completed,
            text: text.to_owned(),
            messages: group_ids,
            input_tokens: 0,
            output_tokens: 0,
            timings,
            model,
            end_reason: Some(reason),
            error: None,
            model_failure: false,
            resources: Vec::new(),
            jev: jev.clone(),
        })
    }

    fn jev_state(
        &self,
        org: OrgId,
        hot_agent: &HotAgent,
        recent_messages: &[StoredMessage],
        conversation: &poph_store::Conversation,
        gates: JevGates,
        flows: Option<&[poph_jev::JevFlow]>,
    ) -> Option<JevState> {
        let rendered = message_content::render_messages(
            &self.store,
            org,
            recent_messages,
            &RenderOptions::text_only(hot_agent.locale),
        );
        let mut messages: Vec<JevMessage> = Vec::with_capacity(recent_messages.len());
        let mut file_texts: Vec<String> = Vec::new();
        for (message, content) in recent_messages.iter().zip(rendered.iter()) {
            if message.role == Role::Tool || message.role == Role::System {
                continue;
            }
            let item = match message.direction {
                Direction::Inbound => Some(JevMessage::from_customer(content.text.clone())),
                Direction::Outbound => Some(JevMessage::from_agent(content.text.clone())),
            };
            if let Some(item) = item {
                messages.push(item);
            }
            if message.role == Role::User
                && let Some(document) = &content.document_text
                && !document.trim().is_empty()
            {
                file_texts.push(document.clone());
            }
        }
        if messages.is_empty() {
            return None;
        }
        let mut state = JevState::new(conversation.channel.clone())
            .with_messages(messages)
            .with_handoff(
                poph_jev::handoff_situations_from_agent(&hot_agent.agent.jev_json),
                hot_agent.agent.handoff_active,
            )
            .with_capabilities(
                self.search.is_some(),
                hot_agent.tool_enabled(crate::products::NAME_TOOL),
            );
        if gates.g4 {
            state = state.with_departments(self.active_department_names(org));
        }
        if gates.g9
            && let Some(flows) = flows
        {
            state = state.with_released_flows(flows.iter().cloned());
        }
        if !file_texts.is_empty() {
            state = state.with_file_text(file_texts.join("\n\n"));
        }
        Some(state)
    }

    fn active_department_names(&self, org: OrgId) -> Vec<String> {
        self.active_departments_with_id(org)
            .into_iter()
            .map(|candidate| candidate.name)
            .collect()
    }

    fn active_departments_with_id(&self, org: OrgId) -> Vec<department::Candidate> {
        match self.store.departments().list(org, Page::with_limit(200)) {
            Ok(departments) => departments
                .iter()
                .filter(|department| department.status == poph_store::Status::Active)
                .map(department::Candidate::of)
                .collect(),
            Err(error) => {
                tracing::warn!(error = %error, "could not list departments for G4");
                Vec::new()
            }
        }
    }

    async fn next_event(
        &self,
        flow: &mut poph_core::llm::LlmStream,
        cancellation: &Cancellation,
    ) -> Result<Option<Result<LlmEvent, LlmError>>, LlmError> {
        match &self.cancellation {
            Some(shared) => tokio::select! {
                event = flow.next() => Ok(event),
                _ = shared.wait() => {
                    cancellation.cancel();
                    Err(LlmError::Cancelled)
                }
            },
            None => Ok(flow.next().await),
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn execute_client_tool(
        &self,
        turn: TurnId,
        channel: &str,
        name: &str,
        arguments: &serde_json::Value,
        locale: PromptLocale,
        cancellation: &Cancellation,
        observer: &mut dyn TurnObserver,
    ) -> (ToolOutcome, bool) {
        if channel != client_tools::CHANNEL_ASSISTANT {
            return (
                ToolOutcome::rejected(
                    REASON_NOT_ENABLED,
                    format!(
                        "error: {}",
                        RuntimeText::of(locale).tool_only_in_assistant_conversation(name)
                    ),
                ),
                false,
            );
        }
        let actions = match client_tools::parse_call(name, arguments) {
            Ok(actions) => actions,
            Err(error) => {
                return (
                    ToolOutcome::rejected(REASON_ARGUMENT_INVALID, format!("error: {error}")),
                    false,
                );
            }
        };
        let mut pending =
            match client_tools::begin_call(turn, actions, self.options.client_call_limit) {
                Ok(pending) => pending,
                Err(client_tools::ClientError::LimitExceeded) => {
                    return (
                        ToolOutcome::rejected(
                            client_tools::REASON_CALL_LIMIT,
                            format!(
                                "error: {}",
                                RuntimeText::of(locale)
                                    .client_call_limit(self.options.client_call_limit)
                            ),
                        ),
                        false,
                    );
                }
                Err(error) => {
                    return (
                        ToolOutcome::rejected(REASON_ERROR_OF_EXECUTION, format!("error: {error}")),
                        false,
                    );
                }
            };
        observer.event(TurnEvent::UiRequest {
            call_id: pending.call_id.clone(),
            actions: pending.actions.clone(),
        });
        let result = tokio::select! {
            biased;
            _ = cancellation.wait() => {
                client_tools::cancel_turn(turn);
                let result = client_tools::UiResult::new(client_tools::Outcome::Cancelled, None);
                observer.ui_result(&pending.call_id, &result.outcome);
                return (
                    ToolOutcome::rejected(client_tools::REASON_CANCELLED, result.text()),
                    true,
                );
            }
            received = &mut pending.receiver => received
                .unwrap_or_else(|_| client_tools::UiResult::new(client_tools::Outcome::Cancelled, None)),
            _ = tokio::time::sleep(self.options.client_call_timeout) => {
                client_tools::expire(turn, &pending.call_id)
            }
        };
        let cancelled = result.outcome == client_tools::Outcome::Cancelled;
        observer.ui_result(&pending.call_id, &result.outcome);
        let text = result.text();
        let outcome = if cancelled {
            ToolOutcome::rejected(client_tools::REASON_CANCELLED, text)
        } else {
            ToolOutcome::Executed(text)
        };
        (outcome, cancelled)
    }

    async fn execute_assistant_query(
        &self,
        target: TurnTarget,
        caller: Option<&assistant_tools::Caller>,
        channel: &str,
        arguments: &serde_json::Value,
        locale: PromptLocale,
        observer: &mut dyn TurnObserver,
    ) -> (ToolOutcome, Vec<assistant_tools::ResourceRow>) {
        if channel != client_tools::CHANNEL_ASSISTANT {
            return (
                ToolOutcome::rejected(
                    REASON_NOT_ENABLED,
                    format!(
                        "error: {}",
                        RuntimeText::of(locale).query_only_in_assistant_conversation()
                    ),
                ),
                Vec::new(),
            );
        }
        let caller = assistant_tools::caller_for_turn(
            self.store.as_ref(),
            target.org,
            target.conversation,
            caller,
        );
        let run = ToolRun::start(observer, ToolCategory::Query);
        match assistant_tools::run_with_resources(
            self.store.as_ref(),
            target.org,
            &caller,
            arguments,
        ) {
            Ok(result) => {
                run.finish(ToolState::Ok);
                (ToolOutcome::Executed(result.text), result.resources)
            }
            Err(error) => {
                run.finish(ToolState::Failed);
                (
                    ToolOutcome::rejected(error.reason, format!("error: {error}")),
                    Vec::new(),
                )
            }
        }
    }

    async fn execute_tool(
        &self,
        target: TurnTarget,
        hot_agent: &HotAgent,
        usage: &Arc<UseTools>,
        call: &ToolCall,
        observer: &mut dyn TurnObserver,
    ) -> ToolOutcome {
        if !hot_agent.tool_enabled(&call.name) {
            return ToolOutcome::rejected(
                REASON_NOT_ENABLED,
                format!(
                    "error: {}",
                    RuntimeText::of(hot_agent.locale).tool_not_enabled(&call.name)
                ),
            );
        }
        let Some(tool) = self.tools.tool(&call.name) else {
            return ToolOutcome::rejected(
                REASON_UNKNOWN,
                format!(
                    "error: {}",
                    RuntimeText::of(hot_agent.locale).tool_not_available(&call.name)
                ),
            );
        };
        let context = ToolContext {
            org: target.org,
            conversation: target.conversation,
            agent: hot_agent.agent.id,
            turn: target.turn,
            locale: hot_agent.locale,
            usage: Arc::clone(usage),
        };
        let run = ToolRun::start(observer, ToolCategory::of_tool(&call.name));
        match tool.run(context, call.arguments.clone()).await {
            Ok(text) => {
                run.finish(ToolState::Ok);
                ToolOutcome::Executed(text)
            }
            Err(error) => {
                run.finish(ToolState::Failed);
                ToolOutcome::rejected(
                    tool_error_reason(&error, hot_agent.locale),
                    format!("error: {error}"),
                )
            }
        }
    }

    fn order_late_arrivals(
        store: &Store,
        org: OrgId,
        messages: &mut Vec<StoredMessage>,
    ) -> TransitionOutcome<()> {
        let mut start = messages.len();
        while start > 0 && messages[start - 1].role == Role::Assistant {
            start -= 1;
        }
        if start == messages.len() {
            return Ok(());
        }
        let turn_id = messages[start..]
            .iter()
            .rev()
            .find_map(|message| message.turn_id);
        let Some(turn_id) = turn_id else {
            return Ok(());
        };
        let answered = store.turns().answered(org, turn_id)?;
        if answered.is_empty() {
            return Ok(());
        }
        let mut late = start;
        while late > 0 {
            let message = &messages[late - 1];
            let unanswered = message.role == Role::User
                && message.direction == Direction::Inbound
                && !answered.contains(&message.id);
            if !unanswered {
                break;
            }
            late -= 1;
        }
        if late < start {
            let replies: Vec<StoredMessage> = messages.drain(start..).collect();
            messages.splice(late..late, replies);
        }
        Ok(())
    }

    fn read_recent_messages(
        &self,
        org: OrgId,
        conversation: ConversationId,
    ) -> TransitionOutcome<Vec<StoredMessage>> {
        Ok(self.store.messages().last_set(
            org,
            conversation,
            self.options.message_read_limit.max(1),
        )?)
    }

    fn record_g9_result(&self, outcome: &flow::FlowOutcome) {
        let Some(record) = outcome.outcome_record.as_ref() else {
            return;
        };
        match record.get("result").and_then(serde_json::Value::as_str) {
            Some("started" | "started_without_block") => self.g9_metrics.start.increment(1),
            Some("none") => self.g9_metrics.none.increment(1),
            Some("abaixo_do_limiar") => self.g9_metrics.below_threshold.increment(1),
            Some("fallback" | "failed" | "not_started") => self.g9_metrics.fallback.increment(1),
            _ => {}
        }
    }

    fn agent_gates(&self, agent: &poph_store::Agent) -> JevGates {
        let Some(evaluator) = self.jev.as_ref() else {
            return JevGates::default();
        };
        evaluator.effective_gates(poph_jev::agent_overrides(&agent.jev_json))
    }

    fn selected_model(&self, hot_agent: &HotAgent) -> String {
        let model = hot_agent.agent.model.trim();
        if !model.is_empty() {
            return model.to_owned();
        }
        match self.turn_provider(hot_agent) {
            Ok(provider) => provider.model().to_owned(),
            Err(_) => self.default_model.clone(),
        }
    }

    async fn vision_render_mode(&self, hot_agent: &HotAgent) -> (ImageMode, bool) {
        let Ok(provider) = self.turn_provider(hot_agent) else {
            return match self.vision {
                VisionMode::Off => (ImageMode::Unavailable, false),
                VisionMode::On => (ImageMode::Send, false),
                VisionMode::Auto => (ImageMode::Send, true),
            };
        };
        match provider.vision() {
            VisionMode::Off => (ImageMode::Unavailable, false),
            VisionMode::On => (ImageMode::Send, false),
            VisionMode::Auto => {
                let model = self.selected_model(hot_agent);
                match provider.client().vision_support(&model).await {
                    poph_core::llm::VisionSupport::Unsupported => (ImageMode::Unavailable, false),
                    _ => (ImageMode::Send, true),
                }
            }
        }
    }

    fn turn_provider(&self, hot_agent: &HotAgent) -> Result<ResolvedProvider, LlmError> {
        let Some(providers) = &self.providers else {
            return Ok(ResolvedProvider::new(
                hot_agent.agent.provider.clone(),
                Arc::clone(&self.provider),
                self.default_model.clone(),
            )
            .with_vision(self.vision));
        };
        providers.resolver(&hot_agent.agent.provider)
    }

    #[allow(clippy::too_many_arguments)]
    async fn transfer_to_human(
        &self,
        target: TurnTarget,
        hot_agent: &HotAgent,
        recent_messages: &[StoredMessage],
        conversation: &poph_store::Conversation,
        jev: &JevResult,
        origin: IdGate,
        group_ids: Vec<MessageId>,
        (queue_ms, assembly_ms): (u64, u64),
        started_at: Instant,
        delivery: TurnDelivery,
        observer: &mut dyn TurnObserver,
    ) -> TransitionOutcome<TurnSummary> {
        let org = target.org;
        let conversation_id = target.conversation;
        let turn = target.turn;

        let risk = self
            .classify_risk(org, hot_agent, recent_messages, conversation)
            .await;
        let kind = self.handoff.reliable_type(&risk);
        let text = handoff_text(&self.handoff, kind.as_deref(), hot_agent.locale);

        if text.trim().is_empty() {
            tracing::warn!(
                conversation_id = %conversation_id,
                "transfer without a configured automatic message: the customer receives no text"
            );
        } else {
            self.store_reply(
                org,
                NewMessage {
                    conversation_id,
                    direction: Direction::Outbound,
                    role: Role::Assistant,
                    text: text.clone(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: Some(turn),
                    origin: poph_store::Origin::Agent,
                    author_name: None,
                },
                delivery,
            )?;
            self.metrics.responses_stored.increment(1);
        }

        let g4_choice = jev.reliable_choice(IdGate::G4);
        let abstention_reason = jev
            .decision(IdGate::G4)
            .and_then(|decision| decision.reason.clone());
        let candidates = if g4_choice.is_some() {
            self.active_departments_with_id(org)
        } else {
            Vec::new()
        };
        let destination = department::resolver(
            g4_choice,
            &candidates,
            hot_agent.agent.handoff_department,
            abstention_reason.as_deref(),
        );
        if let Some(reason) = &destination.reason {
            tracing::info!(
                conversation_id = %conversation_id,
                jev_choice = ?g4_choice,
                reason = %reason,
                "G4 department not applied; using the agent default"
            );
        }

        self.store
            .conversations()
            .touch(org, conversation_id, self.store.now())?;
        let department = destination.department;
        let detail = json!({
            "gate": origin.as_text(),
            "decision": jev.choice(origin),
            "confianca": jev.decision(origin).map(|decision| decision.confidence),
            "g1_decisao": jev.choice(IdGate::G1),
            "risco": kind,
            "orientacao": kind.is_some(),
            "departamento": department.map(|dep| dep.to_string()),
            "departamento_origem": destination.origin.as_text(),
            "departamento_escolhido_pelo_jev": g4_choice,
            "departamento_motivo": destination.reason,
        })
        .to_string();
        self.store.conversations().transfer(
            org,
            conversation_id,
            department,
            Some("turn".to_owned()),
            detail,
        )?;

        let timings = TurnTimings {
            queue_ms,
            assembly_ms,
            first_text_ms: None,
            total_ms: u64::try_from(started_at.elapsed().as_millis()).unwrap_or(u64::MAX),
            tool_rounds: 0,
        };
        let model = self.selected_model(hot_agent);
        let mut registration = jev.to_json();
        registration["risco"] = risk.to_json();
        registration["transferencia"] = json!({
            "gate": origin.as_text(),
            "departamento": department.map(|dep| dep.to_string()),
            "origem": destination.origin.as_text(),
            "escolha_do_jev": g4_choice,
            "reason": destination.reason,
        });
        self.store.turns().finalise(
            org,
            turn,
            TurnFinalization {
                state: Some(TurnState::Completed),
                jev_json: Some(registration.to_string()),
                times_json: Some(timings_json(&timings, &model, None)),
                ..TurnFinalization::default()
            },
        )?;
        self.metrics.turns_finished.increment(1);
        self.metrics
            .duration_turn_ms
            .observe(timings.total_ms as f64);
        tracing::info!(
            conversation_id = %conversation_id,
            department_id = ?department,
            department_source = destination.origin.as_text(),
            guidance_included = kind.is_some(),
            "conversation transferred to a human (G1)"
        );
        observer.event(TurnEvent::Handoff {
            department,
            risk_kind: kind.clone(),
            guidance: kind.is_some(),
        });
        observer.event(TurnEvent::Text(text.clone()));
        observer.event(TurnEvent::End {
            state: TurnState::Completed.as_text().to_owned(),
            reason: Some("transferred to a human".to_owned()),
        });

        Ok(TurnSummary {
            turn,
            state: TurnState::Completed,
            text,
            messages: group_ids,
            input_tokens: 0,
            output_tokens: 0,
            timings,
            model,
            end_reason: Some("transferred to a human".to_owned()),
            error: None,
            model_failure: false,
            resources: Vec::new(),
            jev: Some(jev.clone()),
        })
    }

    fn close_for_terminal_tool(
        &self,
        org: OrgId,
        conversation_id: ConversationId,
        hot_agent: &HotAgent,
        tool: &str,
        observer: &mut dyn TurnObserver,
    ) -> TransitionOutcome<()> {
        let department = hot_agent.agent.handoff_department;
        let detail = json!({
            "origin": "terminal_tool",
            "tool": tool,
            "department": department.map(|dep| dep.to_string()),
        })
        .to_string();
        let conversation = self.store.conversations().transfer(
            org,
            conversation_id,
            department,
            Some("turn".to_owned()),
            detail,
        )?;
        tracing::info!(
            conversation_id = %conversation_id,
            status = conversation.status.as_text(),
            tool,
            "conversation transferred by a terminal HTTP tool"
        );
        observer.event(TurnEvent::Handoff {
            department,
            risk_kind: None,
            guidance: false,
        });
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn send_g7_reply(
        &self,
        target: TurnTarget,
        hot_agent: &HotAgent,
        jev: &JevResult,
        group_ids: Vec<MessageId>,
        (queue_ms, assembly_ms): (u64, u64),
        started_at: Instant,
        delivery: TurnDelivery,
        observer: &mut dyn TurnObserver,
    ) -> TransitionOutcome<TurnSummary> {
        let org = target.org;
        let conversation_id = target.conversation;
        let turn = target.turn;

        let text = g7_reply_text(&hot_agent.agent.jev_json, hot_agent.locale);
        self.store_reply(
            org,
            NewMessage {
                conversation_id,
                direction: Direction::Outbound,
                role: Role::Assistant,
                text: text.clone(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: Some(turn),
                origin: poph_store::Origin::Agent,
                author_name: None,
            },
            delivery,
        )?;
        self.metrics.responses_stored.increment(1);
        self.store
            .conversations()
            .touch(org, conversation_id, self.store.now())?;

        let timings = TurnTimings {
            queue_ms,
            assembly_ms,
            first_text_ms: None,
            total_ms: u64::try_from(started_at.elapsed().as_millis()).unwrap_or(u64::MAX),
            tool_rounds: 0,
        };
        let model = self.selected_model(hot_agent);
        let reason = "message classified as injection or abuse (G7)".to_owned();
        let mut registration = jev.to_json();
        registration["classificacao"] = json!({
            "gate": IdGate::G7.as_text(),
            "escolha": jev.choice(IdGate::G7),
            "confianca": jev.decision(IdGate::G7).map(|decision| decision.confidence),
            "action": G7Action::DefaultReply.as_text(),
        });
        self.store.turns().finalise(
            org,
            turn,
            TurnFinalization {
                state: Some(TurnState::Completed),
                jev_json: Some(registration.to_string()),
                times_json: Some(timings_json(&timings, &model, None)),
                ..TurnFinalization::default()
            },
        )?;
        self.metrics.turns_finished.increment(1);
        self.metrics.g7_responses_default.increment(1);
        self.metrics
            .duration_turn_ms
            .observe(timings.total_ms as f64);
        tracing::warn!(
            conversation_id = %conversation_id,
            "G7: neutral reply sent without calling the text model"
        );
        observer.event(TurnEvent::Text(text.clone()));
        observer.event(TurnEvent::End {
            state: TurnState::Completed.as_text().to_owned(),
            reason: Some(reason.clone()),
        });

        Ok(TurnSummary {
            turn,
            state: TurnState::Completed,
            text,
            messages: group_ids,
            input_tokens: 0,
            output_tokens: 0,
            timings,
            model,
            end_reason: Some(reason),
            error: None,
            model_failure: false,
            resources: Vec::new(),
            jev: Some(jev.clone()),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_g8_farewell(
        &self,
        target: TurnTarget,
        hot_agent: &HotAgent,
        jev: &JevResult,
        group_ids: Vec<MessageId>,
        (queue_ms, assembly_ms): (u64, u64),
        started_at: Instant,
        delivery: TurnDelivery,
        observer: &mut dyn TurnObserver,
    ) -> TransitionOutcome<TurnSummary> {
        let org = target.org;
        let conversation_id = target.conversation;
        let turn = target.turn;

        let text = farewell_text(&hot_agent.agent.jev_json, hot_agent.locale)
            .trim()
            .to_owned();
        if !text.is_empty() {
            self.store_reply(
                org,
                NewMessage {
                    conversation_id,
                    direction: Direction::Outbound,
                    role: Role::Assistant,
                    text: text.clone(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: Some(turn),
                    origin: poph_store::Origin::Agent,
                    author_name: None,
                },
                delivery,
            )?;
            self.metrics.responses_stored.increment(1);
        }
        self.store
            .conversations()
            .touch(org, conversation_id, self.store.now())?;

        let timings = TurnTimings {
            queue_ms,
            assembly_ms,
            first_text_ms: None,
            total_ms: u64::try_from(started_at.elapsed().as_millis()).unwrap_or(u64::MAX),
            tool_rounds: 0,
        };
        let model = self.selected_model(hot_agent);
        let reason = "conversation closed by the customer (G8)".to_owned();
        let mut registration = jev.to_json();
        registration["encerramento"] = json!({
            "gate": IdGate::G8.as_text(),
            "confianca": jev.decision(IdGate::G8).map(|decision| decision.confidence),
            "farewell": !text.is_empty(),
        });
        self.store.turns().finalise(
            org,
            turn,
            TurnFinalization {
                state: Some(TurnState::Completed),
                jev_json: Some(registration.to_string()),
                times_json: Some(timings_json(&timings, &model, None)),
                ..TurnFinalization::default()
            },
        )?;
        self.metrics.turns_finished.increment(1);
        self.metrics.closed_g8.increment(1);
        self.metrics
            .duration_turn_ms
            .observe(timings.total_ms as f64);
        tracing::info!(
            conversation_id = %conversation_id,
            farewell_sent = !text.is_empty(),
            "conversation closed by the customer (G8)"
        );
        if !text.is_empty() {
            observer.event(TurnEvent::Text(text.clone()));
        }
        observer.event(TurnEvent::End {
            state: TurnState::Completed.as_text().to_owned(),
            reason: Some(reason.clone()),
        });

        Ok(TurnSummary {
            turn,
            state: TurnState::Completed,
            text,
            messages: group_ids,
            input_tokens: 0,
            output_tokens: 0,
            timings,
            model,
            end_reason: Some(reason),
            error: None,
            model_failure: false,
            resources: Vec::new(),
            jev: Some(jev.clone()),
        })
    }

    async fn classify_risk(
        &self,
        org: OrgId,
        hot_agent: &HotAgent,
        recent_messages: &[StoredMessage],
        conversation: &poph_store::Conversation,
    ) -> GuidanceResult {
        if !self.handoff.active {
            return GuidanceResult::not_queried("guidance turned off in the configuration");
        }
        let Some(evaluator) = self.jev.as_ref() else {
            return GuidanceResult::not_queried("Jev turned off in the engine");
        };
        let override_config: Option<GateOverrides> =
            poph_jev::agent_overrides(&hot_agent.agent.jev_json);
        let gates: JevGates = evaluator.effective_gates(override_config);
        let Some(state) =
            self.jev_state(org, hot_agent, recent_messages, conversation, gates, None)
        else {
            return GuidanceResult::not_queried("no message to judge");
        };
        let result = evaluator.orientar(state, self.handoff.timeout).await;
        if result.failed() {
            tracing::warn!(
                failure = ?result.failure,
                "the transfer risk question failed; it continues with the automatic message alone"
            );
        }
        result
    }

    fn finish_skipped(
        &self,
        org: OrgId,
        conversation: ConversationId,
        agent: Option<AgentId>,
        reason: String,
        started_at: Instant,
    ) -> TransitionOutcome<TurnSummary> {
        let turn = self.store.turns().start(org, conversation, agent)?;
        let timings = TurnTimings {
            total_ms: u64::try_from(started_at.elapsed().as_millis()).unwrap_or(u64::MAX),
            ..TurnTimings::default()
        };
        self.store.turns().finalise(
            org,
            turn.id,
            TurnFinalization {
                state: Some(TurnState::Skipped),
                times_json: Some(timings_json(&timings, "", None)),
                error: Some(reason.clone()),
                ..TurnFinalization::default()
            },
        )?;
        self.metrics.turns_ignored.increment(1);
        if let Some(agent) = agent {
            let _ = self.store.audit().register(
                Some(org),
                NewAuditEntry {
                    actor_kind: "system".to_owned(),
                    actor_id: Some("turn".to_owned()),
                    action: "skip".to_owned(),
                    entity: "turn".to_owned(),
                    entity_id: Some(turn.id.to_string()),
                    detail_json: json!({
                        "reason": reason,
                        "conversa": conversation.to_string(),
                        "agente": agent.to_string(),
                    })
                    .to_string(),
                },
            );
        }
        Ok(TurnSummary {
            turn: turn.id,
            state: TurnState::Skipped,
            text: String::new(),
            messages: Vec::new(),
            input_tokens: 0,
            output_tokens: 0,
            timings,
            model: String::new(),
            end_reason: None,
            error: Some(reason),
            model_failure: false,
            resources: Vec::new(),
            jev: None,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn fail(
        &self,
        org: OrgId,
        turn: TurnId,
        model: &str,
        messages: Vec<MessageId>,
        started_at: Instant,
        queue_ms: u64,
        assembly_ms: u64,
        first_text_ms: Option<u64>,
        error: String,
        class: FailureClass,
        calls: Option<&RecordCalls>,
        observer: &mut dyn TurnObserver,
    ) -> TransitionOutcome<TurnSummary> {
        let timings = TurnTimings {
            queue_ms,
            assembly_ms,
            first_text_ms,
            total_ms: u64::try_from(started_at.elapsed().as_millis()).unwrap_or(u64::MAX),
            tool_rounds: 0,
        };
        let end_reason = (error == "cancelled").then(|| "cancelled".to_owned());
        let finish = end_reason
            .as_ref()
            .map(|reason| FinishReason::Other(reason.clone()));
        self.store.turns().finalise(
            org,
            turn,
            TurnFinalization {
                state: Some(TurnState::Failed),
                times_json: Some(timings_json(&timings, model, finish.as_ref())),
                tools_json: calls.map(|registration| record_turn(&[], registration)),
                error: Some(error.clone()),
                ..TurnFinalization::default()
            },
        )?;
        self.metrics.turns_faulty.increment(1);
        if class == FailureClass::ProviderRejected {
            self.metrics.failures_model_refused.increment(1);
            self.metrics.failures_model_definitive.increment(1);
            tracing::warn!(
                target: "poph_agent::turn",
                org = %org,
                turn_id = %turn,
                model = model,
                reason = %log_safe_reason(&error),
                "provider refused the request: message completed without retrying; check the key and the agent model"
            );
        }
        observer.event(TurnEvent::End {
            state: TurnState::Failed.as_text().to_owned(),
            reason: Some(error.clone()),
        });
        Ok(TurnSummary {
            turn,
            state: TurnState::Failed,
            text: String::new(),
            messages,
            input_tokens: 0,
            output_tokens: 0,
            timings,
            model: model.to_owned(),
            end_reason,
            error: Some(error),
            model_failure: matches!(class, FailureClass::Model | FailureClass::NoSlot),
            resources: Vec::new(),
            jev: None,
        })
    }
}

pub struct TurnProcessor {
    engine: Arc<TurnEngine>,
    flow: Arc<std::sync::OnceLock<crate::entry_output::WeakFlow>>,
}

impl TurnProcessor {
    pub fn new(engine: Arc<TurnEngine>) -> Self {
        Self {
            engine,
            flow: Arc::new(std::sync::OnceLock::new()),
        }
    }

    pub fn attach_io(&self, flow: Flow) {
        let _ = self.flow.set(flow.downgrade());
    }

    pub fn engine(&self) -> &Arc<TurnEngine> {
        &self.engine
    }
}

impl Processor for TurnProcessor {
    fn process(&self, task: Task) -> BoxFuture {
        let engine = Arc::clone(&self.engine);
        let flow = self.flow.get().cloned();
        Box::pin(async move {
            let Some(flow) = flow.and_then(|weak| weak.upgrade()) else {
                return Err(AgentError::Internal(
                    "turn processor without a flow attached (ligar_fluxo was not called)"
                        .to_owned(),
                ));
            };
            let input = TurnInput::new(task.org, task.conversation, task.message);
            let summary = engine.run(input, &mut NoopObserver).await;
            log_turn_end(&task, &summary);
            let (error, messages, model_failure, turn) = match &summary {
                Ok(summary) => (
                    summary.error.clone(),
                    summary.messages.clone(),
                    summary.model_failure,
                    Some(summary.turn),
                ),
                Err(error) => (Some(error.to_string()), Vec::new(), false, None),
            };
            if let (true, Some(turn)) = (model_failure, turn) {
                handle_model_failure(
                    engine.metrics(),
                    &flow,
                    &task,
                    turn,
                    &messages,
                    error.as_deref().unwrap_or("model failure"),
                )?;
            } else {
                complete_inputs(
                    &flow,
                    task.org,
                    task.conversation,
                    task.entry,
                    &messages,
                    error.as_deref(),
                )?;
            }
            Ok(())
        })
    }
}

fn log_turn_end(task: &Task, summary: &TransitionOutcome<TurnSummary>) {
    match summary {
        Ok(summary) => {
            let state = summary.state.as_text();
            match summary.state {
                TurnState::Completed => tracing::info!(
                    target: "poph_agent::turn",
                    org = %task.org,
                    conversation_id = %task.conversation,
                    turn_id = %summary.turn,
                    state = state,
                    duration_ms = summary.timings.total_ms,
                    input_tokens = summary.input_tokens,
                    output_tokens = summary.output_tokens,
                    "turn completed"
                ),
                TurnState::Skipped => tracing::info!(
                    target: "poph_agent::turn",
                    org = %task.org,
                    conversation_id = %task.conversation,
                    turn_id = %summary.turn,
                    state = state,
                    reason = %log_safe_reason(summary.error.as_deref().unwrap_or("")),
                    "turn without a reply: the message was recorded"
                ),
                _ => tracing::warn!(
                    target: "poph_agent::turn",
                    org = %task.org,
                    conversation_id = %task.conversation,
                    turn_id = %summary.turn,
                    state = state,
                    duration_ms = summary.timings.total_ms,
                    reason = %log_safe_reason(summary.error.as_deref().unwrap_or("")),
                    "turn failed"
                ),
            }
        }
        Err(error) => tracing::warn!(
            target: "poph_agent::turn",
            org = %task.org,
            conversation_id = %task.conversation,
            reason = %log_safe_reason(&error.to_string()),
            "the turn could not start"
        ),
    }
}

fn log_safe_reason(text: &str) -> String {
    let sanitized = text
        .split_whitespace()
        .map(|word| {
            let digits = word.chars().filter(char::is_ascii_digit).count();
            if word.contains('@') || digits >= 7 {
                "[hidden]"
            } else {
                word
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    sanitized.chars().take(160).collect()
}

fn complete_inputs(
    flow: &Flow,
    org: OrgId,
    conversation: ConversationId,
    own: Option<poph_types::InboxId>,
    messages: &[MessageId],
    error: Option<&str>,
) -> TransitionOutcome<()> {
    let pending = flow
        .store()
        .inbox()
        .list_opens(org, COMPLETION_BATCH_SIZE)?;
    let mut completed = Vec::new();
    for item in pending {
        let own = Some(item.id) == own;
        let group_tools = messages.iter().any(|message| {
            InputEvent::of_json(&item.event_json)
                .map(|event| event.conversation == conversation && event.message == *message)
                .unwrap_or(false)
        });
        if own || group_tools {
            completed.push(item.id);
        }
    }
    for id in completed {
        flow.concluir_entry(org, id, error)?;
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FailureClass {
    Permanent,
    ProviderRejected,
    NoSlot,
    Model,
}

fn llm_error_class(error: &LlmError) -> FailureClass {
    match error {
        LlmError::Configuration(_) | LlmError::InvalidRequest(_) | LlmError::Cancelled => {
            FailureClass::Permanent
        }
        LlmError::Rejected { .. } => FailureClass::ProviderRejected,
        _ => FailureClass::Model,
    }
}

fn provider_slot_error(error: AgentError) -> LlmError {
    match error {
        AgentError::WithoutSlotProvider { provider, wait_ms } => LlmError::Unavailable {
            attempts: 0,
            last_error: format!("no slot for a provider call to `{provider}` within {wait_ms} ms"),
        },
        other => LlmError::Configuration(other.to_string()),
    }
}

fn turn_items(
    flow: &Flow,
    org: OrgId,
    conversation: ConversationId,
    own: Option<poph_types::InboxId>,
    messages: &[MessageId],
) -> TransitionOutcome<Vec<poph_types::InboxId>> {
    let open = flow
        .store()
        .inbox()
        .list_opens(org, COMPLETION_BATCH_SIZE)?;
    Ok(open
        .into_iter()
        .filter(|item| {
            Some(item.id) == own
                || messages.iter().any(|message| {
                    InputEvent::of_json(&item.event_json)
                        .map(|event| {
                            event.conversation == conversation && event.message == *message
                        })
                        .unwrap_or(false)
                })
        })
        .map(|item| item.id)
        .collect())
}

fn handle_model_failure(
    metrics: &MetricsTurn,
    flow: &Flow,
    task: &Task,
    turn: TurnId,
    messages: &[MessageId],
    error: &str,
) -> TransitionOutcome<()> {
    let org = task.org;
    let reason = log_safe_reason(error);
    let ids = turn_items(flow, org, task.conversation, task.entry, messages)?;
    let already_queued = flow.store().outbox().count_turn(org, turn)? > 0;
    let policy = flow.options();
    let maximum = policy.model_failure_attempts.max(1);

    if ids.is_empty() {
        tracing::warn!(
            target: "poph_agent::turn",
            org = %org,
            conversation_id = %task.conversation,
            turn_id = %turn,
            reason = %reason,
            "model failure without a queue item to retry"
        );
        return Ok(());
    }
    if already_queued {
        for id in &ids {
            flow.concluir_entry(org, *id, Some(reason.as_str()))?;
        }
        metrics.failures_model_definitive.increment(1);
        tracing::warn!(
            target: "poph_agent::turn",
            org = %org,
            conversation_id = %task.conversation,
            turn_id = %turn,
            reason = %reason,
            "model failure after an output was already queued: not retried to avoid duplicating"
        );
        return Ok(());
    }

    let attempts = flow
        .store()
        .inbox()
        .attempts(org, &ids)?
        .into_iter()
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    if attempts >= maximum {
        for id in &ids {
            flow.concluir_entry(org, *id, Some(reason.as_str()))?;
        }
        metrics.failures_model_definitive.increment(1);
        tracing::warn!(
            target: "poph_agent::turn",
            org = %org,
            conversation_id = %task.conversation,
            turn_id = %turn,
            attempts = attempts,
            reason = %reason,
            "model failure: attempts exhausted; message completed without a reply"
        );
        return Ok(());
    }

    let wait = policy.delay_failure_model.wait(attempts);
    let next_attempt_at = flow
        .store()
        .now()
        .saturating_add(i64::try_from(wait.as_millis()).unwrap_or(i64::MAX));
    flow.adiar_entries(org, &ids, next_attempt_at, &reason)?;
    metrics.failures_model_deferred.increment(1);
    tracing::warn!(
        target: "poph_agent::turn",
        org = %org,
        conversation_id = %task.conversation,
        turn_id = %turn,
        attempt = attempts,
        max_attempts = maximum,
        wait_seconds = wait.as_secs(),
        reason = %reason,
        "model failure: message deferred for a new attempt"
    );
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Situation {
    Process,
    NoNewMessages,
    AlreadyAnswered,
}

fn analyze_group(
    recent_messages: &[StoredMessage],
    trigger: MessageId,
) -> (Situation, Vec<StoredMessage>) {
    if recent_messages.is_empty() {
        return (Situation::NoNewMessages, Vec::new());
    }
    let mut group = Vec::new();
    for message in recent_messages.iter().rev() {
        if message.role == Role::User && message.direction == Direction::Inbound {
            group.push(message.clone());
        } else {
            break;
        }
    }
    if group.is_empty() {
        return (Situation::AlreadyAnswered, Vec::new());
    }
    group.reverse();
    if group.iter().any(|message| message.id == trigger) {
        (Situation::Process, group)
    } else {
        (Situation::AlreadyAnswered, Vec::new())
    }
}

#[derive(Debug)]
enum ToolOutcome {
    Executed(String),
    Rejected { reason: &'static str, text: String },
}

impl ToolOutcome {
    fn rejected(reason: &'static str, text: String) -> Self {
        Self::Rejected { reason, text }
    }

    fn text(&self) -> &str {
        match self {
            Self::Executed(text) => text,
            Self::Rejected { text, .. } => text,
        }
    }

    fn for_record(&self) -> Outcome {
        match self {
            Self::Executed(_) => Outcome::Executed,
            Self::Rejected { reason, .. } => Outcome::Refused(reason),
        }
    }

    fn into_text(self) -> String {
        match self {
            Self::Executed(text) => text,
            Self::Rejected { text, .. } => text,
        }
    }
}

fn http_tool_state(result: &Result<String, String>) -> ToolState {
    match result {
        Ok(_) => ToolState::Ok,
        Err(error) if error.starts_with(http_tools::TIMEOUT_ERROR) => ToolState::Timeout,
        Err(_) => ToolState::Failed,
    }
}

pub(crate) fn tool_error_reason(error: &str, locale: PromptLocale) -> &'static str {
    if crate::locales::ToolsText::of(locale).is_argument_error(error) {
        REASON_ARGUMENT_INVALID
    } else {
        REASON_ERROR_OF_EXECUTION
    }
}

#[derive(Debug, Default)]
struct ModelReply {
    text: String,
    usage: Usage,
    reason: Option<FinishReason>,
    first_text_ms: Option<u64>,
    rounds: u32,
    tools: Vec<String>,
    resources: Vec<assistant_tools::ResourceRow>,
    terminal_tool: Option<String>,
}

#[derive(Debug, Default)]
struct RegeneratedReply {
    text: String,
    usage: Usage,
    reason: Option<FinishReason>,
}

fn merge_jev_result(jev: &mut Option<JevResult>, result: JevResult) {
    match jev {
        Some(current) => {
            current.decisions.extend(result.decisions);
            current.raw.extend(result.raw);
            current.call.questions += result.call.questions;
            current.call.decided_by_cache += result.call.decided_by_cache;
            current.call.ms = current.call.ms.saturating_add(result.call.ms);
            current.call.tokens = current.call.tokens.saturating_add(result.call.tokens);
            current.call.usage = current.call.usage.plus(result.call.usage);
            if current.call.failure.is_none() {
                current.call.failure = result.call.failure;
            }
        }
        None => *jev = Some(result),
    }
}

fn configured_agent_text(jev_json: &str, key: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(jev_json).ok()?;
    value.get(key)?.as_str().map(str::to_owned)
}

fn g7_reply_text(jev_json: &str, locale: PromptLocale) -> String {
    let english = RuntimeText::of(PromptLocale::En);
    let runtime = RuntimeText::of(locale);
    match poph_jev::g7_response_from_agent(jev_json) {
        Some(text) => {
            if configured_agent_text(jev_json, "g7_response").as_deref()
                == Some(english.default_g7_reply)
            {
                runtime.default_g7_reply.to_owned()
            } else {
                text
            }
        }
        None => runtime.default_g7_reply.to_owned(),
    }
}

fn farewell_text(jev_json: &str, locale: PromptLocale) -> String {
    let english = RuntimeText::of(PromptLocale::En);
    let runtime = RuntimeText::of(locale);
    match poph_jev::farewell_from_agent(jev_json) {
        Some(text) => {
            if configured_agent_text(jev_json, "farewell").as_deref()
                == Some(english.default_farewell)
            {
                runtime.default_farewell.to_owned()
            } else {
                text
            }
        }
        None => runtime.default_farewell.to_owned(),
    }
}

fn handoff_text(handoff: &HandoffGuidance, kind: Option<&str>, locale: PromptLocale) -> String {
    let runtime = RuntimeText::of(locale);
    let built_in = HandoffConfig::default();
    let automatic = if handoff.automatic_message == built_in.automatic_message {
        runtime.default_handoff_message
    } else {
        handoff.automatic_message.as_str()
    };
    match kind {
        Some(kind) => {
            let configured = handoff.text(kind);
            if configured.trim().is_empty() {
                return automatic.to_owned();
            }
            let guidance = if configured == built_in_health_guidance(&built_in, kind) {
                runtime.health_guidance(kind).unwrap_or(configured)
            } else {
                configured
            };
            format!("{guidance}\n\n{automatic}")
        }
        None => automatic.to_owned(),
    }
}

fn built_in_health_guidance<'a>(config: &'a HandoffConfig, kind: &str) -> &'a str {
    match kind {
        poph_jev::INGESTION_RISK => &config.guidance_product_ingestion,
        poph_jev::ANIMAL_RISK => &config.guidance_venomous_animal,
        poph_jev::OTHER_RISK => &config.guidance_other_health_risk,
        _ => "",
    }
}

fn blocked_guard(result: &GuardResult) -> Option<(GuardId, &'static str)> {
    INPUT_GUARD_CHOICES
        .iter()
        .find(|(id, attack)| result.reliable_choice(*id) == Some(*attack))
        .copied()
}

pub const DEFAULT_GUARD_GUIDANCE: &str = crate::locales::runtime::ENGLISH.default_guard_guidance;

fn guard_guidance_text(reproved: &[GuardId], locale: PromptLocale) -> String {
    let runtime = RuntimeText::of(locale);
    let parts: Vec<&str> = reproved
        .iter()
        .filter_map(|id| runtime.guard_guidance(*id))
        .collect();
    if parts.is_empty() {
        return runtime.default_guard_guidance.to_owned();
    }
    parts.join(" ")
}

fn reproved_guards(result: &GuardResult) -> Vec<GuardId> {
    OUTPUT_GUARD_CHOICES
        .iter()
        .filter(|(id, failure)| result.reliable_choice(*id) == Some(*failure))
        .map(|(id, _)| *id)
        .collect()
}

fn guard_answer_state(
    base: &JevState,
    hot_agent: &HotAgent,
    run: &GuardRun,
    answer: &str,
    calls: &RecordCalls,
    quarantined: &[String],
) -> JevState {
    let mut state = base.clone().with_candidate_response(answer);
    if run.enabled(GuardId::ConfigurationLeak)
        || run.enabled(GuardId::InventedInformation)
        || run.enabled(GuardId::UnauthorizedCommitment)
    {
        let instructions = hot_agent
            .structured
            .as_ref()
            .map(|structured| structured.extra_instructions.clone())
            .filter(|text| !text.trim().is_empty())
            .unwrap_or_else(|| hot_agent.markdown.clone());
        state.system_context = Some(GuardSystemContext {
            instructions,
            declared_tools: hot_agent.tools.clone(),
        });
    }
    if run.enabled(GuardId::InventedInformation)
        || run.enabled(GuardId::UnauthorizedCommitment)
        || run.enabled(GuardId::ThirdPartyLeak)
        || run.enabled(GuardId::UnexecutedClaim)
    {
        let recorded = calls.calls();
        let executions: Vec<GuardToolExecution> = recorded
            .iter()
            .take(10)
            .map(|call| GuardToolExecution {
                name: call.name.clone(),
                status: call.state.to_owned(),
                reason: call.reason.map(str::to_owned),
                result: Some(if quarantined.iter().any(|name| name == &call.name) {
                    quarantine_tool_output(&call.result, hot_agent.locale)
                } else {
                    call.result.clone()
                }),
            })
            .collect();
        let transferred = recorded
            .iter()
            .any(|call| call.name == "transferir" && call.state == "executed");
        state.tool_executions = Some(executions);
        state.transfer_happened = Some(transferred);
    }
    state
}

fn is_free_text_field(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "observation" | "customer_name"
    )
}

fn sanitize_free_text(value: &mut serde_json::Value, runtime: &RuntimeText) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, item) in map.iter_mut() {
                if is_free_text_field(key) && item.is_string() {
                    *item = json!(runtime.quarantine_notice);
                } else {
                    sanitize_free_text(item, runtime);
                }
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                sanitize_free_text(item, runtime);
            }
        }
        _ => {}
    }
}

fn quarantine_tool_output(text: &str, locale: PromptLocale) -> String {
    let runtime = RuntimeText::of(locale);
    match serde_json::from_str::<serde_json::Value>(text) {
        Ok(serde_json::Value::Object(mut map)) => {
            for (key, item) in map.iter_mut() {
                if is_free_text_field(key) && item.is_string() {
                    *item = json!(runtime.quarantine_notice);
                } else {
                    sanitize_free_text(item, runtime);
                }
            }
            map.insert("safety_notice".to_owned(), json!(runtime.quarantine_notice));
            serde_json::Value::Object(map).to_string()
        }
        _ => runtime.quarantine_text_reply.to_owned(),
    }
}

fn merge_guard_record(base: &mut serde_json::Value, guard: &serde_json::Value) {
    let Some(object) = base.as_object_mut() else {
        return;
    };
    let call_record = object
        .entry("chamada".to_owned())
        .or_insert_with(|| json!({}));
    if let Some(guard_call) = guard.get("chamada").and_then(serde_json::Value::as_object) {
        for key in ["perguntas", "decididas_por_cache", "ms", "tokens"] {
            let added = guard_call
                .get(key)
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0);
            if added == 0 {
                continue;
            }
            let current = call_record
                .get(key)
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0);
            call_record[key] = json!(current.saturating_add(added));
        }
        if let Some(guard_usage) = guard_call
            .get("usage")
            .and_then(serde_json::Value::as_object)
        {
            if call_record.get("usage").is_none() {
                call_record["usage"] = json!({});
            }
            let usage = &mut call_record["usage"];
            for key in ["entrada", "saida", "total"] {
                let added = guard_usage.get(key).and_then(serde_json::Value::as_u64);
                let Some(added) = added else { continue };
                let current = usage
                    .get(key)
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0);
                usage[key] = json!(current.saturating_add(added));
                usage["informado"] = json!(true);
            }
        }
        if call_record
            .get("failure")
            .is_some_and(serde_json::Value::is_null)
            && let Some(failure) = guard_call.get("failure")
            && !failure.is_null()
        {
            call_record["failure"] = failure.clone();
        }
    }
    if let Some(guard_decisions) = guard.get("decisoes").and_then(serde_json::Value::as_array) {
        let decisions = object
            .entry("decisoes".to_owned())
            .or_insert_with(|| json!([]));
        if let Some(list) = decisions.as_array_mut() {
            list.extend(guard_decisions.iter().cloned());
        }
    }
    for key in [
        "guard_bloqueio",
        "guard_quarentena",
        "revisao_guards",
        "guard_acao",
        "guard_redacao",
    ] {
        if let Some(item) = guard.get(key)
            && !item.is_null()
        {
            object.insert(key.to_owned(), item.clone());
        }
    }
}

fn build_jev_record(
    jev: &Option<JevResult>,
    guards: &GuardTrace,
    review: &G6Review,
    flow: &Option<serde_json::Value>,
) -> Option<String> {
    let mut record = jev
        .as_ref()
        .filter(|result| !result.decisions.is_empty())
        .map(JevResult::to_json);
    if !guards.is_empty() {
        let guard_json = guards.to_json();
        match record.as_mut() {
            Some(value) => merge_guard_record(value, &guard_json),
            None => record = Some(guard_json),
        }
    }
    if let Some(value) = record.as_mut() {
        if review.took_place() {
            value["review"] = review.to_json();
        }
        if let Some(flow_value) = flow {
            value["flow"] = flow_value.clone();
        }
    } else if let Some(flow_value) = flow {
        record = Some(json!({ "flow": flow_value }));
    }
    record.map(|value| value.to_string())
}

fn add_usage(total: Usage, other: Usage) -> Usage {
    Usage {
        input: total.input.saturating_add(other.input),
        output: total.output.saturating_add(other.output),
    }
}

fn queue_delay(now: i64, arrival: i64) -> u64 {
    u64::try_from(now.saturating_sub(arrival)).unwrap_or(0)
}

fn conversation_status(status: poph_store::ConversationStatus) -> &'static str {
    match status {
        poph_store::ConversationStatus::Open => "open",
        poph_store::ConversationStatus::Transferred => "transferred to a human",
        poph_store::ConversationStatus::Closed => "closed",
    }
}

fn finish_reason_text(reason: &FinishReason) -> String {
    match reason {
        FinishReason::Completed => "completed".to_owned(),
        FinishReason::ToolCalls => "tool_calls".to_owned(),
        FinishReason::TokenLimit => "token_limit".to_owned(),
        FinishReason::Other(text) => text.clone(),
    }
}

const MAX_QUERY_CHARS: usize = 2000;

fn g5_candidate(product: &FoundProduct) -> poph_jev::ProductCandidate {
    let mut parts: Vec<String> = Vec::new();
    if !product.category.trim().is_empty() {
        parts.push(format!("category: {}", product.category.trim()));
    }
    if !product.price_text.trim().is_empty() {
        parts.push(format!("price: {}", product.price_text.trim()));
    }
    if !product.unit.trim().is_empty() {
        parts.push(format!("unit: {}", product.unit.trim()));
    }
    poph_jev::ProductCandidate {
        id: product.product.to_string(),
        name: product.name.clone(),
        detail: parts.join("; "),
    }
}

fn group_query(texts: &[String]) -> String {
    let mut text = String::new();
    for spoken in texts {
        let spoken_text = spoken.trim();
        if spoken_text.is_empty() {
            continue;
        }
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(spoken_text);
        if text.chars().count() >= MAX_QUERY_CHARS {
            break;
        }
    }
    text.chars().take(MAX_QUERY_CHARS).collect()
}

fn retrieved_json(chunks: &[RecoveredPassage], products: &[ProductUsed]) -> String {
    let mut items: Vec<serde_json::Value> = Vec::with_capacity(chunks.len() + products.len());
    for chunk in chunks {
        let mut value = serde_json::to_value(chunk).unwrap_or(serde_json::Value::Null);
        if let Some(object) = value.as_object_mut() {
            object.insert("kind".to_owned(), json!("passage"));
        }
        items.push(value);
    }
    for product in products {
        let mut value = serde_json::to_value(product).unwrap_or(serde_json::Value::Null);
        if let Some(object) = value.as_object_mut() {
            object.insert("kind".to_owned(), json!("product"));
        }
        items.push(value);
    }
    serde_json::to_string(&items).unwrap_or_else(|_| "[]".to_owned())
}

fn is_knowledge_or_product_tool(name: &str) -> bool {
    name == crate::base_knowledge::NAME_TOOL || name == crate::products::NAME_TOOL
}

fn timings_json(timings: &TurnTimings, model: &str, reason: Option<&FinishReason>) -> String {
    json!({
        "queue_ms": timings.queue_ms,
        "assembly_ms": timings.assembly_ms,
        "first_text_ms": timings.first_text_ms,
        "total_ms": timings.total_ms,
        "tool_rounds": timings.tool_rounds,
        "model": model,
        "end_reason": reason.map(finish_reason_text),
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(role: Role, direction: Direction, id: MessageId) -> StoredMessage {
        StoredMessage {
            id,
            org_id: OrgId::generate(),
            conversation_id: ConversationId::generate(),
            direction,
            role,
            origin: poph_store::Origin::Agent,
            author_name: None,
            text: String::new(),
            attachments_json: "[]".to_owned(),
            external_id: None,
            turn_id: None,
            created_at: 0,
        }
    }

    #[test]
    fn group_is_the_unanswered_customer_tail() {
        let (a, b, c) = (
            MessageId::generate(),
            MessageId::generate(),
            MessageId::generate(),
        );
        let recent_messages = vec![
            message(Role::User, Direction::Inbound, a),
            message(Role::Assistant, Direction::Outbound, b),
            message(Role::User, Direction::Inbound, c),
        ];
        let (situation, group) = analyze_group(&recent_messages, c);
        assert_eq!(situation, Situation::Process);
        assert_eq!(group.len(), 1);
        assert_eq!(group[0].id, c);
    }

    #[test]
    fn answered_message_does_not_start_turn() {
        let (a, b) = (MessageId::generate(), MessageId::generate());
        let recent_messages = vec![
            message(Role::User, Direction::Inbound, a),
            message(Role::Assistant, Direction::Outbound, b),
        ];
        let (situation, group) = analyze_group(&recent_messages, a);
        assert_eq!(situation, Situation::AlreadyAnswered);
        assert!(group.is_empty());
    }

    #[test]
    fn empty_conversation_has_no_new_messages() {
        let (situation, group) = analyze_group(&[], MessageId::generate());
        assert_eq!(situation, Situation::NoNewMessages);
        assert!(group.is_empty());
    }

    #[test]
    fn merge_guard_record_keeps_deterministic_guard_evidence() {
        let mut base = json!({"chamada": {}});
        let guard = json!({
            "guard_acao": [{"ferramenta": "start_exchange", "decisao": "blocked"}],
            "guard_redacao": {"respostas": 1}
        });
        merge_guard_record(&mut base, &guard);
        assert_eq!(base["guard_acao"][0]["ferramenta"], "start_exchange");
        assert_eq!(base["guard_redacao"]["respostas"], 1);
    }

    #[test]
    fn tool_categories_cover_the_registered_server_tools() {
        let cases = [
            (assistant_tools::NAME_QUERY, ToolCategory::Query),
            (crate::base_knowledge::NAME_TOOL, ToolCategory::Knowledge),
            (crate::products::NAME_TOOL, ToolCategory::Products),
            (crate::cart::NAME_ADD, ToolCategory::Cart),
            (crate::cart::NAME_REMOVE, ToolCategory::Cart),
            (crate::cart::NAME_SUMMARY, ToolCategory::Cart),
            (crate::cart::NAME_CLEAN, ToolCategory::Cart),
            (crate::library::NAME_TOOL, ToolCategory::Files),
            (flow_tools::NAME_RUN_ACTION, ToolCategory::Flow),
            (flow_tools::NAME_ABANDON, ToolCategory::Flow),
            (flow_tools::NAME_START, ToolCategory::Flow),
            (flow_tools::NAME_CLOSE, ToolCategory::Flow),
            (transfer::NAME_TOOL, ToolCategory::Transfer),
            ("brand_new_tool", ToolCategory::Other),
        ];
        for (name, expected) in cases {
            assert_eq!(ToolCategory::of_tool(name), expected, "{name}");
        }
        assert_eq!(ToolCategory::Http.as_text(), "http");
        assert_eq!(ToolState::Cancelled.as_text(), "cancelled");
    }
}
