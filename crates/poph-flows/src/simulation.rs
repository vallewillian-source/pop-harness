use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use poph_types::{ActionActor, ExecutionStatus, FieldKind, FlowsConfig, RecordEventKind};

use crate::cache::sha256_of_source;
use crate::compiler::{Compiled, Limits, compile};
use crate::diagnostics::Diagnostic;
use crate::engine::{self, Context, Fields, MAX_DECISION_HOPS, ProducedEffect, State};
use crate::ir::{Destination, Effect, Ir, Step};
use crate::rules::{Data, RuleEvaluator, RuleLimits, preenchido};

pub const SIMULATION_VERSION: u32 = 1;
pub const MAX_TRANSITIONS: usize = 50;
pub const MAX_SIMULATION_NODES: usize = 200;
pub const MAX_DATA_BYTES: usize = 65_536;
pub const MAX_OUTPUT_BYTES: usize = 262_144;
pub const MAX_TOTAL_TIME: Duration = Duration::from_secs(5);
pub const SYNTHETIC_CASE_ID: &str = "simulation-case";
pub const SYNTHETIC_CLIENT_PEER: &str = "simulation-client";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimulationRequest {
    pub source: String,
    pub digest: String,
    #[serde(default)]
    pub actions: Vec<SimulationAction>,
    #[serde(default)]
    pub stop: Option<SimulationStop>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimulationAction {
    pub action: String,
    #[serde(default)]
    pub actor: Option<ActionActor>,
    #[serde(default)]
    pub fields: Fields,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimulationStop {
    pub node: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SimulationStatus {
    Completed,
    Failed,
    Abandoned,
    Waiting,
    Paused,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SimulationStopStatus {
    Reached,
    Pending,
    OutsidePath,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimulationStopResult {
    pub node: String,
    pub status: SimulationStopStatus,
    pub kind: Option<String>,
    pub result: Option<bool>,
    pub destination: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimulationContext {
    pub case_id: String,
    pub client_peer: String,
    pub synthetic: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TimelineEntry {
    StepEntered {
        step: String,
    },
    DecisionResolved {
        decision: String,
        result: bool,
        destination: String,
    },
    ActionExecuted {
        step: String,
        action: String,
        actor: ActionActor,
        destination: String,
        partial: bool,
        waiting: Vec<ActionActor>,
    },
    FieldsFilled {
        step: String,
        fields: Fields,
    },
    StepCompleted {
        step: String,
        action: String,
    },
    EffectCreated {
        effect: EffectIntent,
    },
    ExecutionCompleted {
        end: String,
        outcome: Option<String>,
        ends_service: bool,
    },
    ExecutionFailed {
        node: String,
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectIntent {
    pub key: String,
    pub node: String,
    pub index: usize,
    pub effect: Effect,
}

impl EffectIntent {
    pub fn kind(&self) -> &'static str {
        self.effect.kind()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingField {
    pub step: String,
    pub field: String,
    pub label: String,
    pub kind: FieldKind,
    pub options: Vec<String>,
    pub help: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateAction {
    pub id: String,
    pub label: String,
    pub actor: Option<ActionActor>,
    pub requires: Vec<String>,
    pub missing: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimulationFailure {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimulationState {
    pub status: ExecutionStatus,
    pub node: String,
    pub node_kind: String,
    pub waiting: Vec<ActionActor>,
    pub result: Option<String>,
    pub reason: Option<String>,
    pub data: Data,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Simulation {
    pub version: u32,
    pub digest: String,
    pub status: SimulationStatus,
    pub timeline: Vec<TimelineEntry>,
    pub visited: Vec<String>,
    pub missing: Vec<MissingField>,
    pub candidates: Vec<CandidateAction>,
    pub output: Option<String>,
    pub effects: Vec<EffectIntent>,
    pub transitions: usize,
    pub failure: Option<SimulationFailure>,
    pub stop: Option<SimulationStopResult>,
    pub context: SimulationContext,
    pub state: SimulationState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SimulationError {
    DigestMismatch {
        supplied: String,
        current: String,
    },
    InvalidSource {
        diagnostics: Vec<Diagnostic>,
    },
    TooManyTransitions {
        requested: usize,
        limit: usize,
    },
    StepBudgetExceeded {
        limit: usize,
        node: String,
    },
    DataBudgetExceeded {
        limit: usize,
    },
    OutputBudgetExceeded {
        limit: usize,
    },
    TimeBudgetExceeded {
        limit_ms: u64,
    },
    UnknownStop {
        node: String,
    },
    RulesUnavailable {
        message: String,
    },
    InvalidStructure {
        message: String,
    },
    Rejected {
        action: String,
        message: String,
    },
    UnexpectedAction {
        action: String,
        status: ExecutionStatus,
    },
}

impl SimulationError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::DigestMismatch { .. } => "digest_mismatch",
            Self::InvalidSource { .. } => "invalid_source",
            Self::TooManyTransitions { .. } => "too_many_transitions",
            Self::StepBudgetExceeded { .. } => "step_budget_exceeded",
            Self::DataBudgetExceeded { .. } => "data_budget_exceeded",
            Self::OutputBudgetExceeded { .. } => "output_budget_exceeded",
            Self::TimeBudgetExceeded { .. } => "time_budget_exceeded",
            Self::UnknownStop { .. } => "unknown_stop",
            Self::RulesUnavailable { .. } => "rules_unavailable",
            Self::InvalidStructure { .. } => "invalid_structure",
            Self::Rejected { .. } => "invalid_action",
            Self::UnexpectedAction { .. } => "unexpected_action",
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::DigestMismatch { supplied, current } => format!(
                "the source digest changed: the request carries `{supplied}` and the source hashes to `{current}`"
            ),
            Self::InvalidSource { diagnostics } => diagnostics
                .iter()
                .find(|diagnostic| diagnostic.is_error())
                .map(|diagnostic| diagnostic.message.clone())
                .unwrap_or_else(|| "the flow source does not compile".to_owned()),
            Self::TooManyTransitions { requested, limit } => format!(
                "the trace asks for {requested} user transitions and the limit is {limit} per call"
            ),
            Self::StepBudgetExceeded { limit, node } => format!(
                "the trace passed {limit} visited nodes at `{node}`; the flow looped or the budget is too small"
            ),
            Self::DataBudgetExceeded { limit } => {
                format!("the typed input passed the execution data budget of {limit} bytes")
            }
            Self::OutputBudgetExceeded { limit } => {
                format!("the expanded trace passed the output budget of {limit} bytes")
            }
            Self::TimeBudgetExceeded { limit_ms } => {
                format!("the simulation passed the total time budget of {limit_ms} ms")
            }
            Self::UnknownStop { node } => {
                format!("the stop node `{node}` does not exist in the flow structure")
            }
            Self::RulesUnavailable { message } => {
                format!("the flow rules do not load: {message}")
            }
            Self::InvalidStructure { message } => {
                format!("the flow structure is not executable: {message}")
            }
            Self::Rejected { action, message } => {
                format!("action `{action}` refused: {message}")
            }
            Self::UnexpectedAction { action, status } => format!(
                "action `{action}` came after the execution was {status}: no action follows a terminal outcome"
            ),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SimulationOptions {
    pub limits: Limits,
    pub rule_limits: RuleLimits,
    pub max_transitions: usize,
    pub max_nodes: usize,
    pub max_data_bytes: usize,
    pub max_output_bytes: usize,
    pub max_total_time: Duration,
    pub max_decision_jumps: usize,
    pub case_id: String,
    pub client_peer: String,
}

impl Default for SimulationOptions {
    fn default() -> Self {
        Self {
            limits: Limits::default(),
            rule_limits: RuleLimits::default(),
            max_transitions: MAX_TRANSITIONS,
            max_nodes: MAX_SIMULATION_NODES,
            max_data_bytes: MAX_DATA_BYTES,
            max_output_bytes: MAX_OUTPUT_BYTES,
            max_total_time: MAX_TOTAL_TIME,
            max_decision_jumps: MAX_DECISION_HOPS,
            case_id: SYNTHETIC_CASE_ID.to_owned(),
            client_peer: SYNTHETIC_CLIENT_PEER.to_owned(),
        }
    }
}

impl SimulationOptions {
    pub fn from_config(config: &FlowsConfig) -> Self {
        Self {
            limits: Limits::from_config(config),
            rule_limits: RuleLimits::from_config(config),
            max_decision_jumps: usize::try_from(config.max_decision_hops)
                .unwrap_or(1)
                .max(1),
            ..Self::default()
        }
    }
}

pub fn simulate(
    request: &SimulationRequest,
    options: &SimulationOptions,
) -> Result<Simulation, SimulationError> {
    let started = Instant::now();
    charge_time(started, options)?;
    let current = sha256_of_source(&request.source);
    if request.digest != current {
        return Err(SimulationError::DigestMismatch {
            supplied: request.digest.clone(),
            current,
        });
    }
    let limit = options.max_transitions.min(MAX_TRANSITIONS);
    if request.actions.len() > limit {
        return Err(SimulationError::TooManyTransitions {
            requested: request.actions.len(),
            limit,
        });
    }
    let Compiled { ir, diagnostics } = compile(&request.source, &options.limits);
    let Some(ir) = ir else {
        return Err(SimulationError::InvalidSource { diagnostics });
    };
    let stop_target = match request.stop.as_ref() {
        Some(block) if !node_exists(&ir, &block.node) => {
            return Err(SimulationError::UnknownStop {
                node: block.node.clone(),
            });
        }
        Some(block) => Some(block.node.clone()),
        None => None,
    };
    let evaluator = if ir.defs.is_empty() {
        RuleEvaluator::without_functions()
    } else {
        RuleEvaluator::new_with(
            &request.source,
            &options.limits,
            options.rule_limits.clone(),
        )
        .map_err(|error| SimulationError::RulesUnavailable {
            message: error.to_string(),
        })?
    };
    let context = Context::new(&evaluator)
        .with_case(&options.case_id)
        .with_client(&options.client_peer)
        .with_jump_limit(options.max_decision_jumps);
    let mut state = engine::start(&ir).map_err(invalid_structure)?;
    let mut budget = 0usize;
    let mut timeline: Vec<TimelineEntry> = Vec::new();
    let mut effects: Vec<EffectIntent> = Vec::new();
    let mut output_bytes = 0usize;
    let mut waiting: Vec<ActionActor> = Vec::new();
    let mut applied = 0usize;
    let mut rule_error = false;

    let start = state.current_node.id().to_owned();
    charge(&mut budget, options.max_nodes, &start)?;
    let mut initial = vec![TimelineEntry::StepEntered {
        step: start.clone(),
    }];
    let entered =
        engine::entry_effects(&ir, &start, &state.data, &context).map_err(invalid_structure)?;
    for produced in entered {
        let intent = intent_of(produced);
        initial.push(TimelineEntry::EffectCreated {
            effect: intent.clone(),
        });
        effects.push(intent);
    }
    charge_output(&mut output_bytes, options.max_output_bytes, &initial)?;
    timeline.extend(initial);

    let mut stopped =
        (stop_target.as_deref() == Some(start.as_str())).then(|| reached_step(&start));

    while stopped.is_none() && applied < request.actions.len() {
        charge_time(started, options)?;
        if state.status != ExecutionStatus::Active {
            return Err(SimulationError::UnexpectedAction {
                action: request.actions[applied].action.clone(),
                status: state.status,
            });
        }
        let action = &request.actions[applied];
        let actor = action.actor.unwrap_or(ActionActor::Agent);
        charge_data(&state, &action.fields, options.max_data_bytes)?;
        let outcome = engine::execute_action(
            &ir,
            &state,
            &action.action,
            &action.fields,
            actor,
            None,
            &context,
        )
        .map_err(|error| SimulationError::Rejected {
            action: action.action.clone(),
            message: error.to_string(),
        })?;
        applied += 1;
        let action_trace = action_trace_of(outcome, actor, stop_target.as_deref());
        state = action_trace.state;
        waiting = action_trace.waiting;
        rule_error = action_trace.rule_error;
        for entry in &action_trace.entries {
            if let Some(node) = timeline_node(entry) {
                charge(&mut budget, options.max_nodes, node)?;
            }
        }
        charge_output(
            &mut output_bytes,
            options.max_output_bytes,
            &action_trace.entries,
        )?;
        for entry in action_trace.entries {
            timeline.push(entry);
        }
        for effect in action_trace.effects {
            effects.push(effect);
        }
        if let Some(checkpoint) = action_trace.checkpoint {
            stopped = Some(checkpoint);
            break;
        }
        if state.status == ExecutionStatus::Failed {
            break;
        }
        if let Some(target) = stop_target.as_deref()
            && target == state.current_node.id()
            && matches!(
                state.status,
                ExecutionStatus::Active | ExecutionStatus::Completed
            )
        {
            stopped = Some(reached_destination(target, &state.current_node));
            break;
        }
        charge_time(started, options)?;
    }

    let status = if stopped.is_some() {
        SimulationStatus::Stopped
    } else {
        match state.status {
            ExecutionStatus::Completed => SimulationStatus::Completed,
            ExecutionStatus::Failed => SimulationStatus::Failed,
            ExecutionStatus::Abandoned => SimulationStatus::Abandoned,
            ExecutionStatus::Active => {
                if waiting.is_empty() {
                    SimulationStatus::Paused
                } else {
                    SimulationStatus::Waiting
                }
            }
        }
    };
    let failure = if stopped.is_none() && state.status == ExecutionStatus::Failed {
        Some(failure_of(&state, rule_error))
    } else {
        None
    };
    let stop = stop_target.map(|node| {
        stopped.unwrap_or_else(|| SimulationStopResult {
            node,
            status: if state.status == ExecutionStatus::Active {
                SimulationStopStatus::Pending
            } else {
                SimulationStopStatus::OutsidePath
            },
            kind: None,
            result: None,
            destination: None,
        })
    });
    let (missing, candidates) = match step_of(&ir, &state) {
        Some(step) if state.status == ExecutionStatus::Active => (
            missing_of(step, &state.data),
            candidates_of(step, &state.data),
        ),
        _ => (Vec::new(), Vec::new()),
    };
    let visited = visited_of(&timeline, &state);
    let output = output_of(&effects);
    Ok(Simulation {
        version: SIMULATION_VERSION,
        digest: current,
        status,
        timeline,
        visited,
        missing,
        candidates,
        output,
        effects,
        transitions: applied,
        failure,
        stop,
        context: SimulationContext {
            case_id: options.case_id.clone(),
            client_peer: options.client_peer.clone(),
            synthetic: true,
        },
        state: SimulationState {
            status: state.status,
            node: state.current_node.id().to_owned(),
            node_kind: node_kind(&state.current_node).to_owned(),
            waiting,
            result: state.result.clone(),
            reason: state.reason.clone(),
            data: state.data.clone(),
        },
    })
}

struct ActionTrace {
    state: State,
    entries: Vec<TimelineEntry>,
    effects: Vec<EffectIntent>,
    waiting: Vec<ActionActor>,
    rule_error: bool,
    checkpoint: Option<SimulationStopResult>,
}

fn action_trace_of(
    outcome: engine::TransitionOutcome,
    actor: ActionActor,
    stop: Option<&str>,
) -> ActionTrace {
    let mut state = outcome.new_state;
    let mut produced: HashMap<String, ProducedEffect> = outcome
        .effects
        .into_iter()
        .map(|effect| (effect.key.clone(), effect))
        .collect();
    let mut entries: Vec<TimelineEntry> = Vec::new();
    let mut effects: Vec<EffectIntent> = Vec::new();
    let mut checkpoint = None;
    for event in &outcome.events {
        if event.kind == RecordEventKind::EffectCreated {
            if let Some(key) = event.payload.get("key").and_then(Json::as_str)
                && let Some(produced) = produced.remove(key)
            {
                let intent = intent_of(produced);
                let component = match &intent.effect {
                    Effect::SendDocument { component, .. } => Some(component.clone()),
                    _ => None,
                };
                entries.push(TimelineEntry::EffectCreated {
                    effect: intent.clone(),
                });
                effects.push(intent);
                if let (Some(target), Some(component)) = (stop, component)
                    && target == component
                {
                    state.current_node = Destination::Component {
                        id: component.clone(),
                    };
                    state.status = ExecutionStatus::Active;
                    state.result = None;
                    state.reason = None;
                    state.actors_who_acted.clear();
                    checkpoint = Some(SimulationStopResult {
                        node: component,
                        status: SimulationStopStatus::Reached,
                        kind: Some("component".to_owned()),
                        result: None,
                        destination: None,
                    });
                    break;
                }
            }
            continue;
        }
        let Some(entry) = entry_of_event(event, actor) else {
            continue;
        };
        let resolution = match (&entry, stop) {
            (
                TimelineEntry::DecisionResolved {
                    decision,
                    result,
                    destination,
                },
                Some(target),
            ) if decision == target => Some((decision.clone(), *result, destination.clone())),
            _ => None,
        };
        entries.push(entry);
        if let Some((decision, result, destination)) = resolution {
            state.current_node = Destination::Decision {
                id: decision.clone(),
            };
            state.status = ExecutionStatus::Active;
            state.result = None;
            state.reason = None;
            state.actors_who_acted.clear();
            checkpoint = Some(SimulationStopResult {
                node: decision,
                status: SimulationStopStatus::Reached,
                kind: Some("decision".to_owned()),
                result: Some(result),
                destination: Some(destination),
            });
            break;
        }
    }
    let checkpointed = checkpoint.is_some();
    ActionTrace {
        state,
        entries,
        effects,
        waiting: if checkpointed {
            Vec::new()
        } else {
            outcome.waiting
        },
        rule_error: if checkpointed {
            false
        } else {
            outcome.rule_error
        },
        checkpoint,
    }
}

fn reached_step(step: &str) -> SimulationStopResult {
    SimulationStopResult {
        node: step.to_owned(),
        status: SimulationStopStatus::Reached,
        kind: Some("step".to_owned()),
        result: None,
        destination: None,
    }
}

fn reached_destination(node: &str, destination: &Destination) -> SimulationStopResult {
    SimulationStopResult {
        node: node.to_owned(),
        status: SimulationStopStatus::Reached,
        kind: Some(node_kind(destination).to_owned()),
        result: None,
        destination: None,
    }
}

fn charge(budget: &mut usize, limit: usize, node: &str) -> Result<(), SimulationError> {
    *budget += 1;
    if *budget > limit {
        return Err(SimulationError::StepBudgetExceeded {
            limit,
            node: node.to_owned(),
        });
    }
    Ok(())
}

fn charge_time(started: Instant, options: &SimulationOptions) -> Result<(), SimulationError> {
    if started.elapsed() > options.max_total_time {
        return Err(SimulationError::TimeBudgetExceeded {
            limit_ms: u64::try_from(options.max_total_time.as_millis()).unwrap_or(u64::MAX),
        });
    }
    Ok(())
}

fn charge_data(state: &State, fields: &Fields, limit: usize) -> Result<(), SimulationError> {
    let stored = serde_json::to_vec(&state.data)
        .map(|data| data.len())
        .unwrap_or(usize::MAX);
    let incoming = serde_json::to_vec(fields)
        .map(|data| data.len())
        .unwrap_or(usize::MAX);
    if stored.saturating_add(incoming) > limit {
        return Err(SimulationError::DataBudgetExceeded { limit });
    }
    Ok(())
}

fn charge_output(
    used: &mut usize,
    limit: usize,
    entries: &[TimelineEntry],
) -> Result<(), SimulationError> {
    let added = serde_json::to_vec(entries)
        .map(|entry| entry.len())
        .unwrap_or(usize::MAX);
    *used = used.saturating_add(added);
    if *used > limit {
        return Err(SimulationError::OutputBudgetExceeded { limit });
    }
    Ok(())
}

fn invalid_structure(error: poph_types::DomainError) -> SimulationError {
    SimulationError::InvalidStructure {
        message: error.to_string(),
    }
}

fn intent_of(effect: ProducedEffect) -> EffectIntent {
    EffectIntent {
        key: effect.key,
        node: effect.no,
        index: effect.index,
        effect: effect.effect,
    }
}

fn node_exists(ir: &Ir, node: &str) -> bool {
    ir.steps.iter().any(|step| step.id == node)
        || ir.decisions.iter().any(|decision| decision.id == node)
        || ir.components.iter().any(|component| component.id() == node)
        || ir.ends.iter().any(|end| end.id == node)
}

fn node_kind(destination: &Destination) -> &'static str {
    match destination {
        Destination::Step { .. } => "step",
        Destination::Decision { .. } => "decision",
        Destination::Component { .. } => "component",
        Destination::End { .. } => "end",
    }
}

fn step_of<'a>(ir: &'a Ir, state: &State) -> Option<&'a Step> {
    match &state.current_node {
        Destination::Step { id } => ir.steps.iter().find(|step| step.id == *id),
        _ => None,
    }
}

fn missing_of(step: &Step, data: &Data) -> Vec<MissingField> {
    let recorded = engine::step_data(data, &step.id);
    step.fields
        .iter()
        .filter(|field| field.required && !preenchido(recorded.get(&field.id)))
        .map(|field| MissingField {
            step: step.id.clone(),
            field: field.id.clone(),
            label: field.label.clone(),
            kind: field.kind,
            options: field.options.clone(),
            help: field.help.clone(),
        })
        .collect()
}

fn candidates_of(step: &Step, data: &Data) -> Vec<CandidateAction> {
    let recorded = engine::step_data(data, &step.id);
    step.actions
        .iter()
        .map(|action| CandidateAction {
            id: action.id.clone(),
            label: action.label.clone(),
            actor: action.actor,
            missing: action
                .requires
                .iter()
                .filter(|field| !preenchido(recorded.get(*field)))
                .cloned()
                .collect(),
            requires: action.requires.clone(),
        })
        .collect()
}

fn output_of(effects: &[EffectIntent]) -> Option<String> {
    effects
        .iter()
        .filter_map(|intent| match &intent.effect {
            Effect::MessageToCustomer { text } => Some(text.clone()),
            _ => None,
        })
        .next_back()
}

fn failure_of(state: &State, rule_error: bool) -> SimulationFailure {
    let message = state.reason.clone().unwrap_or_default();
    let timed_out = message.contains("deadline") || message.contains("cancelled");
    let code = if rule_error && timed_out {
        "rule_timeout"
    } else if rule_error {
        "rule_limit"
    } else if message.contains("decision cycle") {
        "decision_cycle"
    } else if message.contains("chained decisions") {
        "decision_budget"
    } else {
        "execution_failed"
    };
    SimulationFailure {
        code: code.to_owned(),
        message,
    }
}

fn visited_of(timeline: &[TimelineEntry], state: &State) -> Vec<String> {
    let mut visited: Vec<String> = Vec::new();
    for entry in timeline {
        if let Some(node) = timeline_node(entry) {
            if !visited.iter().any(|seen| seen == node) {
                visited.push(node.to_owned());
            }
        } else if let TimelineEntry::EffectCreated { effect } = entry
            && let Effect::SendDocument { component, .. } = &effect.effect
            && !visited.iter().any(|seen| seen == component)
        {
            visited.push(component.clone());
        }
    }
    let current = state.current_node.id();
    if !visited.iter().any(|seen| seen == current) {
        visited.push(current.to_owned());
    }
    visited
}

fn timeline_node(entry: &TimelineEntry) -> Option<&str> {
    match entry {
        TimelineEntry::StepEntered { step } => Some(step),
        TimelineEntry::DecisionResolved { decision, .. } => Some(decision),
        TimelineEntry::ExecutionCompleted { end, .. } => Some(end),
        TimelineEntry::ExecutionFailed { node, .. } => Some(node),
        _ => None,
    }
}

fn entry_of_event(event: &engine::Event, actor: ActionActor) -> Option<TimelineEntry> {
    let text = |key: &str| event.payload.get(key).and_then(Json::as_str);
    match event.kind {
        RecordEventKind::StepEntered => Some(TimelineEntry::StepEntered {
            step: text("step")?.to_owned(),
        }),
        RecordEventKind::DecisionResolved => Some(TimelineEntry::DecisionResolved {
            decision: text("decision")?.to_owned(),
            result: event.payload.get("result").and_then(Json::as_bool)?,
            destination: event
                .payload
                .get("destination")
                .and_then(|destination| destination.get("id"))
                .and_then(Json::as_str)?
                .to_owned(),
        }),
        RecordEventKind::ActionExecuted => Some(TimelineEntry::ActionExecuted {
            step: text("step")?.to_owned(),
            action: text("action")?.to_owned(),
            actor,
            destination: event
                .payload
                .get("destination")
                .and_then(|destination| destination.get("id"))
                .and_then(Json::as_str)?
                .to_owned(),
            partial: event
                .payload
                .get("partial")
                .and_then(Json::as_bool)
                .unwrap_or(false),
            waiting: event
                .payload
                .get("waiting")
                .and_then(Json::as_array)
                .map(|actors| {
                    actors
                        .iter()
                        .filter_map(Json::as_str)
                        .filter_map(|actor| ActionActor::from_text(actor).ok())
                        .collect()
                })
                .unwrap_or_default(),
        }),
        RecordEventKind::FieldsFilled => Some(TimelineEntry::FieldsFilled {
            step: text("step")?.to_owned(),
            fields: serde_json::from_value(event.payload.get("fields")?.clone()).ok()?,
        }),
        RecordEventKind::StepCompleted => Some(TimelineEntry::StepCompleted {
            step: text("step")?.to_owned(),
            action: text("action")?.to_owned(),
        }),
        RecordEventKind::ExecutionCompleted => Some(TimelineEntry::ExecutionCompleted {
            end: text("end")?.to_owned(),
            outcome: event
                .payload
                .get("result")
                .and_then(Json::as_str)
                .map(str::to_owned),
            ends_service: event
                .payload
                .get("closes_service")
                .and_then(Json::as_bool)
                .unwrap_or(false),
        }),
        RecordEventKind::ExecutionFailed => Some(TimelineEntry::ExecutionFailed {
            node: text("no")?.to_owned(),
            reason: text("reason")?.to_owned(),
        }),
        _ => None,
    }
}
