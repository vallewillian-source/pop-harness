use std::sync::Arc;

use poph_flows::Limits;
use poph_flows::cache::{RevisionCache, RevisionKey};
use poph_flows::engine::{self, Context as ContextEngine, State as StateEngine};
use poph_flows::ir::Ir;
use poph_flows::prompt::render_block_with_locale;
use poph_flows::rules::{Data, RuleEvaluator, RuleLimits};
use poph_jev::{G9_NONE, IdGate, JevFlow, JevResult};
use poph_store::{
    Case, Execution, ExecutionStart, Flow, FlowRevision, JevDecision, Status, Store, StoreError,
    TransitionEffect,
};
use poph_types::{
    ActionActor, AgentId, ConversationId, DomainError, EventActor, FlowsConfig, OrgId, PromptLocale,
};
use serde_json::{Value, json};

use crate::flows_transition::{effect_of_transition, state_for_database};
use crate::locales::ContextText;

pub const NAME_TOOL_START: &str = "fluxo_iniciar";

pub const ABRE_FLOWS: &str = "<fluxos_de_atendimento>";
pub const CLOSES_FLOWS: &str = "</fluxos_de_atendimento>";

pub(crate) const NOTE_OF_EFFECT: &str = crate::locales::context::ENGLISH.effect_note;

pub fn apply_note_of_effect(text: String, effects: usize, locale: PromptLocale) -> String {
    if effects == 0 {
        return text;
    }
    format!("{text}\n{}", ContextText::of(locale).effect_note)
}

#[derive(Clone)]
pub struct AdjustmentsFlow {
    active: bool,
    limits: Limits,
    jumps: usize,
    cache: Arc<RevisionCache>,
}

impl AdjustmentsFlow {
    pub fn of_config(config: &FlowsConfig) -> Self {
        Self {
            active: config.enabled,
            limits: Limits::from_config(config),
            jumps: usize::try_from(config.max_decision_hops)
                .unwrap_or(1)
                .max(1),
            cache: Arc::new(RevisionCache::new(
                usize::try_from(config.revision_cache_mb).unwrap_or(usize::MAX),
            )),
        }
    }

    pub fn active(&self) -> bool {
        self.active
    }

    pub(crate) fn jumps(&self) -> usize {
        self.jumps
    }

    pub fn with_cache(mut self, cache: Arc<RevisionCache>) -> Self {
        self.cache = cache;
        self
    }
}

pub(crate) struct Preparation {
    pub case: Case,
    pub active: Option<Execution>,
    pub released: Vec<JevFlow>,
}

#[derive(Default)]
pub(crate) struct FlowOutcome {
    pub text: Option<String>,
    pub outcome_record: Option<Value>,
    pub in_progress: bool,
    pub reservation: bool,
}

impl FlowOutcome {
    fn without_flow() -> Self {
        Self::default()
    }

    fn in_progress(mut self) -> Self {
        self.in_progress = true;
        self
    }

    fn reservation(mut self) -> Self {
        self.reservation = true;
        self
    }
}

pub(crate) fn prepare(
    adjustments: &AdjustmentsFlow,
    store: &Store,
    org: OrgId,
    conversation: ConversationId,
    agent: AgentId,
) -> Option<Preparation> {
    if !adjustments.active {
        return None;
    }
    let case = match store.cases().by_conversation(org, conversation) {
        Ok(Some(case)) => case,
        Ok(None) => {
            tracing::debug!(
                conversation = %conversation,
                "the conversation has no Case: the turn continues without a flow in this turn"
            );
            return None;
        }
        Err(error) => {
            tracing::warn!(error = %error, "could not read the Case of the conversation");
            return None;
        }
    };
    let active = match store.executions().active_of_case(org, case.id) {
        Ok(active) => active,
        Err(error) => {
            tracing::warn!(error = %error, case = %case.id, "could not read the active execution");
            return None;
        }
    };
    if active.is_some() {
        return Some(Preparation {
            case,
            active,
            released: Vec::new(),
        });
    }
    let flows = match store.flows().list_from_agent(org, agent) {
        Ok(flows) => flows,
        Err(error) => {
            tracing::warn!(error = %error, agent = %agent, "could not list the agent flows");
            return None;
        }
    };
    let mut released = Vec::new();
    for flow in flows {
        if flow.status != Status::Active || flow.current_revision.is_none() {
            continue;
        }
        let Some(ir) = ir_vigente(adjustments, store, org, &flow) else {
            continue;
        };
        released.push(flow_jev(&flow, &ir));
    }
    Some(Preparation {
        case,
        active: None,
        released,
    })
}

fn flow_jev(flow: &Flow, ir: &Ir) -> JevFlow {
    JevFlow {
        id: flow.slug.clone(),
        name: flow.name.clone(),
        when: ir.trigger.when.clone(),
        not_when: ir.trigger.not_when.clone().unwrap_or_default(),
        examples: ir.trigger.examples.clone(),
    }
}

fn ir_vigente(
    adjustments: &AdjustmentsFlow,
    store: &Store,
    org: OrgId,
    flow: &Flow,
) -> Option<Arc<Ir>> {
    let revision = match store.revisions().current(org, flow.id) {
        Ok(Some(revision)) => revision,
        Ok(None) => return None,
        Err(error) => {
            tracing::warn!(error = %error, flow = %flow.id, "could not read the current revision");
            return None;
        }
    };
    load_ir(adjustments, flow, &revision)
}

fn load_ir(adjustments: &AdjustmentsFlow, flow: &Flow, revision: &FlowRevision) -> Option<Arc<Ir>> {
    let stored = match Ir::from_json(&revision.definition_json) {
        Ok(ir) => ir,
        Err(error) => {
            tracing::error!(
                error = %error,
                revision = %revision.id,
                "the stored IR of the revision is not readable JSON"
            );
            return None;
        }
    };
    let key = RevisionKey::with_hash(
        flow.slug.clone(),
        u32::try_from(revision.number).unwrap_or(u32::MAX),
        revision.source_sha256.clone(),
    );
    match adjustments
        .cache
        .load(&key, &stored, &revision.source, &adjustments.limits)
    {
        Ok(ir) => Some(ir),
        Err(failure) => {
            tracing::error!(
                failure = failure.code(),
                revision = %revision.id,
                "the published revision does not match the stored text"
            );
            None
        }
    }
}

fn state_of_execution(
    ir: &Ir,
    execution: &Execution,
    actors_that_acted: Vec<ActionActor>,
) -> Option<StateEngine> {
    let data: Data = match serde_json::from_str(&execution.data_json) {
        Ok(data) => data,
        Err(error) => {
            tracing::warn!(error = %error, execution = %execution.id, "the execution data cannot be read");
            return None;
        }
    };
    let current_node = if ir
        .steps
        .iter()
        .any(|step| step.id == execution.current_node)
    {
        poph_flows::ir::Destination::Step {
            id: execution.current_node.clone(),
        }
    } else if ir
        .decisions
        .iter()
        .any(|decision| decision.id == execution.current_node)
    {
        poph_flows::ir::Destination::Decision {
            id: execution.current_node.clone(),
        }
    } else if let Some(end) = ir.ends.iter().find(|end| end.id == execution.current_node) {
        poph_flows::ir::Destination::End {
            id: end.id.clone(),
            result: end.result.clone(),
            ends_service: end.ends_service,
        }
    } else if ir
        .components
        .iter()
        .any(|component| component.id() == execution.current_node)
    {
        poph_flows::ir::Destination::Component {
            id: execution.current_node.clone(),
        }
    } else {
        tracing::warn!(
            no = %execution.current_node,
            execution = %execution.id,
            "the execution node does not exist in the revision IR"
        );
        return None;
    };
    Some(StateEngine {
        flow_id: ir.flow.id.clone(),
        status: execution.status,
        current_node,
        data,
        actors_who_acted: actors_that_acted,
        result: execution.result.clone(),
        reason: execution.end_reason.clone(),
        keys: Default::default(),
    })
}

pub(crate) fn block_of_execution(
    adjustments: &AdjustmentsFlow,
    store: &Store,
    org: OrgId,
    execution: &Execution,
    locale: PromptLocale,
) -> Option<(String, Arc<Ir>)> {
    let revision = match store.revisions().get_by_id(org, execution.revision_id) {
        Ok(revision) => revision,
        Err(error) => {
            tracing::warn!(error = %error, revision = %execution.revision_id, "the execution revision cannot be read");
            return None;
        }
    };
    let flow = match store.flows().get(org, execution.flow_id) {
        Ok(flow) => flow,
        Err(error) => {
            tracing::warn!(error = %error, flow = %execution.flow_id, "the execution flow cannot be read");
            return None;
        }
    };
    let ir = load_ir(adjustments, &flow, &revision)?;
    let state = state_of_execution(&ir, execution, Vec::new())?;
    Some((render_block_with_locale(&ir, &state, locale), ir))
}

pub(crate) struct LoadOfAction {
    pub ir: Arc<Ir>,
    pub evaluator: RuleEvaluator,
    pub state: StateEngine,
}

pub(crate) fn load_for_act(
    adjustments: &AdjustmentsFlow,
    store: &Store,
    org: OrgId,
    execution: &Execution,
) -> Option<LoadOfAction> {
    let revision = match store.revisions().get_by_id(org, execution.revision_id) {
        Ok(revision) => revision,
        Err(error) => {
            tracing::warn!(error = %error, revision = %execution.revision_id, "the execution revision cannot be read");
            return None;
        }
    };
    let flow = match store.flows().get(org, execution.flow_id) {
        Ok(flow) => flow,
        Err(error) => {
            tracing::warn!(error = %error, flow = %execution.flow_id, "the execution flow cannot be read");
            return None;
        }
    };
    let ir = load_ir(adjustments, &flow, &revision)?;
    let evaluator = evaluator_of_revision(&revision, &ir, &adjustments.limits)?;
    let actors = match store.executions().stages(org, execution.id) {
        Ok(steps) => steps
            .iter()
            .rev()
            .find(|step| step.node_id == execution.current_node)
            .map(|step| step.acting_actors.clone())
            .unwrap_or_default(),
        Err(error) => {
            tracing::warn!(error = %error, execution = %execution.id, "the execution stages cannot be read");
            return None;
        }
    };
    let state = state_of_execution(&ir, execution, actors)?;
    Some(LoadOfAction {
        ir,
        evaluator,
        state,
    })
}

fn evaluator_of_revision(
    revision: &FlowRevision,
    ir: &Ir,
    limits: &Limits,
) -> Option<RuleEvaluator> {
    if ir.defs.is_empty() {
        return Some(RuleEvaluator::without_functions());
    }
    match RuleEvaluator::new_with(&revision.source, limits, RuleLimits::default()) {
        Ok(evaluator) => Some(evaluator),
        Err(error) => {
            tracing::error!(
                error = %error,
                revision = %revision.id,
                "the revision rules do not load"
            );
            None
        }
    }
}

pub(crate) enum Beginning {
    Open {
        execution: Box<Execution>,
        effects: usize,
    },
    AlreadyActive,
    Rejected(String),
}

pub(crate) enum Initiator<'a> {
    Jev(JevDecision<'a>),
    Agent,
}

impl Initiator<'_> {
    fn actor(&self) -> (EventActor, Option<&'static str>) {
        match self {
            Self::Jev(_) => (EventActor::Jev, Some("g9")),
            Self::Agent => (EventActor::Agent, None),
        }
    }

    fn decision(&self) -> Option<JevDecision<'_>> {
        match self {
            Self::Jev(decision) => Some(decision.clone()),
            Self::Agent => None,
        }
    }
}

pub(crate) fn start(
    adjustments: &AdjustmentsFlow,
    store: &Store,
    org: OrgId,
    case: &Case,
    slug: &str,
    who: Initiator<'_>,
    idempotency_key: Option<&str>,
) -> Result<Beginning, StoreError> {
    let flow = match store.flows().by_slug(org, slug) {
        Ok(Some(flow)) => flow,
        Ok(None) => {
            return Ok(Beginning::Rejected(format!(
                "the flow `{slug}` does not exist in the organization"
            )));
        }
        Err(error) => return Err(error),
    };
    if flow.status != Status::Active {
        return Ok(Beginning::Rejected(format!(
            "the flow `{slug}` is inactive and does not start a new execution"
        )));
    }
    let released = store.flows().list_from_agent(org, case.agent_id)?;
    if !released.iter().any(|released| released.id == flow.id) {
        return Ok(Beginning::Rejected(format!(
            "the flow `{slug}` is not released to the agent of this service"
        )));
    }
    let revision = match store.revisions().current(org, flow.id)? {
        Some(revision) => revision,
        None => {
            return Ok(Beginning::Rejected(format!(
                "the flow `{slug}` does not have a published revision"
            )));
        }
    };
    let Some(ir) = load_ir(adjustments, &flow, &revision) else {
        return Ok(Beginning::Rejected(format!(
            "the published revision of the flow `{slug}` does not load"
        )));
    };
    let state = match engine::start(&ir) {
        Ok(state) => state,
        Err(error) => {
            return Ok(Beginning::Rejected(format!(
                "the flow `{slug}` has no valid starting step: {error}"
            )));
        }
    };
    let evaluator = RuleEvaluator::without_functions();
    let text_of_case = case.id.to_string();
    let mut context = ContextEngine::new(&evaluator)
        .with_case(&text_of_case)
        .with_jump_limit(adjustments.jumps);
    if let Some(peer) = case.external_peer.as_deref() {
        context = context.with_client(peer);
    }
    let effects: Vec<TransitionEffect> =
        match engine::entry_effects(&ir, state.current_node.id(), &state.data, &context) {
            Ok(effects) => effects.iter().map(effect_of_transition).collect(),
            Err(error) => {
                return Ok(Beginning::Rejected(format!(
                    "the effects of the entry step of the flow `{slug}` do not resolve: {error}"
                )));
            }
        };
    let (actor, actor_ref) = who.actor();
    let beginning_effects = effects.len();
    let beginning = ExecutionStart {
        case: case.id,
        flow: flow.id,
        revision: revision.id,
        actor,
        actor_ref,
        jev_decision: who.decision(),
        initial_state: state_for_database(&state),
        inbound_effects: effects,
        idempotency_key,
    };
    let effects_towards_entry = beginning_effects;
    match store.executions().start_execution(org, beginning) {
        Ok(stored) => Ok(Beginning::Open {
            execution: Box::new(stored.execution),
            effects: effects_towards_entry,
        }),
        Err(StoreError::Domain(DomainError::ExecutionAlreadyActive { .. })) => {
            Ok(Beginning::AlreadyActive)
        }
        Err(StoreError::Domain(other)) => Ok(Beginning::Rejected(other.to_string())),
        Err(error) => Err(error),
    }
}

pub fn block_catalog(flows: &[JevFlow], tool: bool, locale: PromptLocale) -> Option<String> {
    if flows.is_empty() {
        return None;
    }
    let text = ContextText::of(locale);
    let mut block = String::with_capacity(120 + flows.len() * 200);
    block.push_str(ABRE_FLOWS);
    block.push('\n');
    if tool {
        block.push_str(&fill(text.flows_tool_intro, &[NAME_TOOL_START]));
    } else {
        block.push_str(text.flows_info_intro);
    }
    for flow in flows {
        let when = flow.when.trim();
        if when.is_empty() {
            block.push_str(&fill(text.flow_line, &[&flow.id, &flow.name]));
        } else {
            block.push_str(&fill(
                text.flow_line_when,
                &[&flow.id, &flow.name, &a_line(when)],
            ));
        }
    }
    block.push_str(CLOSES_FLOWS);
    Some(block)
}

fn fill(template: &str, args: &[&str]) -> String {
    let mut output = String::with_capacity(template.len() + 32);
    let mut rest = template;
    for arg in args {
        match rest.split_once("{}") {
            Some((head, tail)) => {
                output.push_str(head);
                output.push_str(arg);
                rest = tail;
            }
            None => break,
        }
    }
    output.push_str(rest);
    output
}

fn a_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) enum NoStartReason {
    None,
    BelowThreshold,
    Failed,
    NotAsked,
}

pub(crate) fn reason_without_beginning(jev: Option<&JevResult>, g9_linked: bool) -> NoStartReason {
    let Some(jev) = jev else {
        return NoStartReason::NotAsked;
    };
    match jev.response(IdGate::G9) {
        Some(raw) if raw.choice.as_deref() == Some(G9_NONE) => NoStartReason::None,
        Some(_) => NoStartReason::BelowThreshold,
        None if g9_linked && jev.failed() => NoStartReason::Failed,
        None => NoStartReason::NotAsked,
    }
}

fn outcome_record(result: &str) -> Value {
    json!({ "result": result })
}

fn record_started(execution: &Execution, ir: &Ir) -> Value {
    json!({
        "result": "started",
        "flow": ir.flow.id,
        "execution": execution.id.to_string(),
        "step": execution.current_node,
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn decide(
    adjustments: &AdjustmentsFlow,
    store: &Store,
    org: OrgId,
    preparation: Option<&Preparation>,
    jev: Option<&JevResult>,
    g9_linked: bool,
    tool_of_beginning: bool,
    locale: PromptLocale,
) -> FlowOutcome {
    let Some(preparation) = preparation else {
        return FlowOutcome::without_flow();
    };
    if let Some(active) = preparation.active.as_ref() {
        return match block_of_execution(adjustments, store, org, active, locale) {
            Some((block, ir)) => FlowOutcome {
                text: Some(block),
                outcome_record: Some(json!({
                    "result": "execution_active",
                    "flow": ir.flow.id,
                    "execution": active.id.to_string(),
                    "step": active.current_node,
                })),
                ..FlowOutcome::default()
            }
            .in_progress(),
            None => FlowOutcome {
                outcome_record: Some(json!({
                    "result": "execution_active_without_block",
                    "execution": active.id.to_string(),
                })),
                ..FlowOutcome::default()
            }
            .in_progress(),
        };
    }
    if preparation.released.is_empty() {
        return FlowOutcome::without_flow();
    }

    if let Some(slug) = jev.and_then(|result| result.reliable_choice(IdGate::G9)) {
        let confidence = jev
            .and_then(|result| result.decision(IdGate::G9))
            .map(|decision| decision.confidence);
        let decision = JevDecision {
            choice: slug,
            confidence,
        };
        return match start(
            adjustments,
            store,
            org,
            &preparation.case,
            slug,
            Initiator::Jev(decision),
            None,
        ) {
            Ok(Beginning::Open { execution, effects }) => {
                let block = block_of_execution(adjustments, store, org, &execution, locale);
                match block {
                    Some((text, ir)) => FlowOutcome {
                        text: Some(apply_note_of_effect(text, effects, locale)),
                        outcome_record: Some(record_started(&execution, &ir)),
                        ..FlowOutcome::default()
                    }
                    .in_progress(),
                    None => FlowOutcome {
                        outcome_record: Some(json!({
                            "result": "started_without_block",
                            "flow": slug,
                            "execution": execution.id.to_string(),
                        })),
                        ..FlowOutcome::default()
                    }
                    .in_progress(),
                }
            }
            Ok(Beginning::AlreadyActive) => {
                tracing::info!(
                    case = %preparation.case.id,
                    flow = slug,
                    "G9 chose a flow, but the Case already had an active execution"
                );
                match store.executions().active_of_case(org, preparation.case.id) {
                    Ok(Some(active)) => {
                        let block = block_of_execution(adjustments, store, org, &active, locale);
                        FlowOutcome {
                            text: block.map(|(text, _)| text),
                            outcome_record: Some(json!({
                                "result": "execution_active",
                                "flow": slug,
                                "execution": active.id.to_string(),
                                "reason": "the Case already had an active execution when the Jev chose",
                            })),
                            ..FlowOutcome::default()
                        }
                        .in_progress()
                    }
                    _ => FlowOutcome {
                        outcome_record: Some(json!({
                            "result": "not_started",
                            "flow": slug,
                            "reason": "the Case already had an active execution when the Jev chose",
                        })),
                        ..FlowOutcome::default()
                    }
                    .in_progress(),
                }
            }
            Ok(Beginning::Rejected(reason)) => {
                tracing::warn!(
                    case = %preparation.case.id,
                    flow = slug,
                    reason = %reason,
                    "G9 chose a flow that the validation refused; the catalog goes to the prompt"
                );
                FlowOutcome {
                    text: block_catalog(&preparation.released, tool_of_beginning, locale),
                    outcome_record: Some(json!({
                        "result": "not_started",
                        "flow": slug,
                        "reason": reason,
                    })),
                    ..FlowOutcome::default()
                }
                .reservation()
            }
            Err(error) => {
                tracing::warn!(error = %error, flow = slug, "error starting the flow chosen by G9");
                FlowOutcome {
                    text: block_catalog(&preparation.released, tool_of_beginning, locale),
                    outcome_record: Some(json!({
                        "result": "failed",
                        "flow": slug,
                        "reason": "storage error while starting the execution",
                    })),
                    ..FlowOutcome::default()
                }
                .reservation()
            }
        };
    }

    match reason_without_beginning(jev, g9_linked) {
        NoStartReason::None => FlowOutcome {
            outcome_record: Some(outcome_record("none")),
            ..FlowOutcome::default()
        },
        NoStartReason::BelowThreshold => FlowOutcome {
            outcome_record: Some(outcome_record("abaixo_do_limiar")),
            ..FlowOutcome::default()
        },
        NoStartReason::Failed => FlowOutcome {
            text: block_catalog(&preparation.released, tool_of_beginning, locale),
            outcome_record: Some(outcome_record("fallback")),
            ..FlowOutcome::default()
        }
        .reservation(),
        NoStartReason::NotAsked => FlowOutcome {
            text: block_catalog(&preparation.released, tool_of_beginning, locale),
            outcome_record: Some(outcome_record("reservation")),
            ..FlowOutcome::default()
        }
        .reservation(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use poph_flows::{Limits, compile};
    use poph_store::{NewAgent, NewConversation, NewFlow, NewOrg, RevisionPublication, Store};
    use poph_types::{AgentId, EventActor, FlowsConfig, OrgId};

    use super::{AdjustmentsFlow, Beginning, Initiator, start, state_of_execution};

    const SCRIPT_WITH_COMPONENT: &str = r#"flow(
    id = "send_document",
    name = "Send document",
    start = "collect",
)

step(
    id = "collect",
    name = "Collect",
    actions = [action("next", "Next", goes_to = "send_proposal")],
)

send_document(
    id = "send_proposal",
    name = "Send proposal",
    document = "file_proposal",
    goes_to = end("done"),
)
"#;

    const SCRIPT: &str = r#"flow(
    id = "schedule_visit",
    name = "Schedule visit",
    start = "collect",
    trigger = trigger(when = "O cliente quer marcar visita."),
)

step(
    id = "collect",
    name = "Collection",
    actions = [action("seguir", "Follow", goes_to = end("pronto"))],
)
"#;

    struct Scenario {
        folder: std::path::PathBuf,
        store: Arc<Store>,
        org: OrgId,
        agent: AgentId,
        case: poph_store::Case,
        flow: poph_types::FlowId,
    }

    impl Scenario {
        fn new(label: &str) -> Self {
            let folder = std::env::temp_dir().join(format!(
                "poph-fx23-un-{label}-{}-{}",
                std::process::id(),
                AgentId::generate()
            ));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).expect("test folder");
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
                        name: "Bia".to_owned(),
                        slug: format!("bia-{label}"),
                        ..NewAgent::default()
                    },
                )
                .expect("creates the agent")
                .id;
            store
                .instructions()
                .save(org, agent, 0, "{}", "# Bia", true)
                .expect("stores the instructions");
            let conversation = store
                .conversations()
                .create(
                    org,
                    NewConversation {
                        agent_id: agent,
                        integration_id: None,
                        channel: "cli".to_owned(),
                        external_peer: Some("cliente-ficticio".to_owned()),
                        target_department: None,
                    },
                )
                .expect("opens the conversation")
                .id;
            let case = store
                .cases()
                .by_conversation(org, conversation)
                .expect("reads the Case")
                .expect("the conversation is born with a Case");
            let flow = store
                .flows()
                .create(
                    org,
                    NewFlow {
                        slug: "schedule_visit".to_owned(),
                        name: "Schedule a visit".to_owned(),
                        description: String::new(),
                        draft_source: SCRIPT.to_owned(),
                    },
                )
                .expect("creates the flow");
            let compiled = compile(SCRIPT, &Limits::default());
            let ir = compiled.ir().expect("the test script compiles");
            store
                .revisions()
                .publish_revision(
                    org,
                    flow.id,
                    RevisionPublication {
                        expected: flow.version,
                        source: SCRIPT.to_owned(),
                        definition_json: serde_json::to_string(ir).expect("IR as JSON"),
                        schema_version: Some(ir.schema_version),
                        resolutions_json: "{}".to_owned(),
                        actor_kind: "system".to_owned(),
                        actor_id: None,
                    },
                )
                .expect("publishes the revision");
            Self {
                folder,
                store,
                org,
                agent,
                case,
                flow: flow.id,
            }
        }

        fn release(&self) {
            self.store
                .flows()
                .release(self.org, self.agent, self.flow)
                .expect("releases the flow");
        }

        fn adjustments(&self) -> AdjustmentsFlow {
            AdjustmentsFlow::of_config(&FlowsConfig::default())
        }
    }

    impl Drop for Scenario {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    fn decision<'a>(choice: &'a str) -> poph_store::JevDecision<'a> {
        poph_store::JevDecision {
            choice,
            confidence: Some(0.95),
        }
    }

    #[test]
    fn abre_a_execution_with_a_decision_jev() {
        let scenario = Scenario::new("abre");
        scenario.release();
        let adjustments = scenario.adjustments();
        let beginning = start(
            &adjustments,
            &scenario.store,
            scenario.org,
            &scenario.case,
            "schedule_visit",
            Initiator::Jev(decision("schedule_visit")),
            None,
        )
        .expect("without storage error");
        let Beginning::Open { execution, .. } = beginning else {
            panic!("the execution had to open");
        };
        assert_eq!(execution.current_node, "collect");
        let events = scenario
            .store
            .cases()
            .events(scenario.org, scenario.case.id, None, 20)
            .expect("reads the events");
        let started = events
            .iter()
            .find(|event| event.kind == poph_types::RecordEventKind::FlowStarted)
            .expect("flow started event");
        assert_eq!(started.actor_kind, EventActor::Jev);
        assert!(
            started
                .payload_json
                .contains("\"choice\":\"schedule_visit\"")
        );
    }

    #[test]
    fn flow_inactive_refused_without_write() {
        let scenario = Scenario::new("inativo");
        scenario.release();
        let current = scenario
            .store
            .flows()
            .get(scenario.org, scenario.flow)
            .expect("reads the flow");
        scenario
            .store
            .flows()
            .update(
                scenario.org,
                scenario.flow,
                current.version,
                poph_store::FlowChange {
                    status: Some(poph_store::Status::Inactive),
                    ..poph_store::FlowChange::default()
                },
            )
            .expect("deactivates");
        let adjustments = scenario.adjustments();
        let beginning = start(
            &adjustments,
            &scenario.store,
            scenario.org,
            &scenario.case,
            "schedule_visit",
            Initiator::Jev(decision("schedule_visit")),
            None,
        )
        .expect("without storage error");
        let Beginning::Rejected(reason) = beginning else {
            panic!("an inactive flow had to be refused");
        };
        assert!(
            reason.contains("does not start a new execution"),
            "{reason}"
        );
        assert!(
            scenario
                .store
                .executions()
                .from_case(scenario.org, scenario.case.id, 10)
                .expect("reads the executions")
                .is_empty()
        );
    }

    #[test]
    fn flow_not_released_refused() {
        let scenario = Scenario::new("without-permission");
        let adjustments = scenario.adjustments();
        let beginning = start(
            &adjustments,
            &scenario.store,
            scenario.org,
            &scenario.case,
            "schedule_visit",
            Initiator::Jev(decision("schedule_visit")),
            None,
        )
        .expect("without storage error");
        let Beginning::Rejected(reason) = beginning else {
            panic!("a flow not released had to be refused");
        };
        assert!(
            reason.contains("not released to the agent of this service"),
            "{reason}"
        );
    }

    #[test]
    fn slug_missing_refused() {
        let scenario = Scenario::new("inexistente");
        scenario.release();
        let adjustments = scenario.adjustments();
        let beginning = start(
            &adjustments,
            &scenario.store,
            scenario.org,
            &scenario.case,
            "cancel_all",
            Initiator::Jev(decision("cancel_all")),
            None,
        )
        .expect("without storage error");
        let Beginning::Rejected(reason) = beginning else {
            panic!("a missing slug had to be refused");
        };
        assert!(
            reason.contains("does not exist in the organization"),
            "{reason}"
        );
    }

    #[test]
    fn flow_without_revision_published_refused() {
        let scenario = Scenario::new("without-revision");
        let without_revision = scenario
            .store
            .flows()
            .create(
                scenario.org,
                NewFlow {
                    slug: "without_revision".to_owned(),
                    name: "Without revision".to_owned(),
                    description: String::new(),
                    draft_source: String::new(),
                },
            )
            .expect("creates the flow");
        scenario
            .store
            .flows()
            .release(scenario.org, scenario.agent, without_revision.id)
            .expect("libera");
        let adjustments = scenario.adjustments();
        let beginning = start(
            &adjustments,
            &scenario.store,
            scenario.org,
            &scenario.case,
            "without_revision",
            Initiator::Jev(decision("without_revision")),
            None,
        )
        .expect("without storage error");
        let Beginning::Rejected(reason) = beginning else {
            panic!("a flow without a revision had to be refused");
        };
        assert!(
            reason.contains("does not have a published revision"),
            "{reason}"
        );
    }

    #[test]
    fn execution_stopped_at_component_keeps_the_component_node() {
        let compiled = compile(SCRIPT_WITH_COMPONENT, &Limits::default());
        let ir = compiled.ir().expect("the test flow compiles");
        let execution = poph_store::Execution {
            id: poph_types::ExecutionId::generate(),
            org_id: OrgId::generate(),
            case_id: poph_types::RecordId::generate(),
            flow_id: poph_types::FlowId::generate(),
            revision_id: poph_types::RevisionId::generate(),
            status: poph_types::ExecutionStatus::Active,
            current_node: "send_proposal".to_owned(),
            data_json: "{}".to_owned(),
            result: None,
            end_reason: None,
            started_at: 0,
            finished_at: None,
            version: 1,
        };
        let state = state_of_execution(ir, &execution, Vec::new()).expect("the component exists");
        assert_eq!(
            state.current_node,
            poph_flows::ir::Destination::Component {
                id: "send_proposal".to_owned(),
            }
        );
    }

    #[test]
    fn case_with_execution_active_returns_already_active() {
        let scenario = Scenario::new("ja-ativa");
        scenario.release();
        let adjustments = scenario.adjustments();
        let first = start(
            &adjustments,
            &scenario.store,
            scenario.org,
            &scenario.case,
            "schedule_visit",
            Initiator::Jev(decision("schedule_visit")),
            None,
        )
        .expect("without storage error");
        assert!(matches!(first, Beginning::Open { .. }));
        let second = start(
            &adjustments,
            &scenario.store,
            scenario.org,
            &scenario.case,
            "schedule_visit",
            Initiator::Jev(decision("schedule_visit")),
            None,
        )
        .expect("without storage error");
        assert!(matches!(second, Beginning::AlreadyActive));
        assert_eq!(
            scenario
                .store
                .executions()
                .from_case(scenario.org, scenario.case.id, 10)
                .expect("reads the executions")
                .len(),
            1,
            "one active execution per Case"
        );
    }
}
