use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json, json};

use poph_types::{
    ActionActor, DomainError, DomainResult, EventActor, ExecutionStatus, FieldKind, RecordEventKind,
};

use crate::cache::sha256_of_source;
use crate::ir::{
    Component, Decision, Destination, DocumentFieldValue, DocumentSource, DocumentValue, Effect,
    Field, Ir, Step, send_document_payload_json,
};
use crate::rules::{Data, RuleEvaluator, canonical_text, preenchido};

pub type Fields = Map<String, Json>;

pub const MAX_DECISION_HOPS: usize = 10;

#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    pub case_id: &'a str,
    pub client_peer: &'a str,
    pub evaluator: &'a RuleEvaluator,
    pub max_decision_jumps: usize,
}

impl<'a> Context<'a> {
    pub fn new(evaluator: &'a RuleEvaluator) -> Self {
        Self {
            case_id: "",
            client_peer: "",
            evaluator,
            max_decision_jumps: MAX_DECISION_HOPS,
        }
    }

    pub fn with_case(mut self, case_id: &'a str) -> Self {
        self.case_id = case_id;
        self
    }

    pub fn with_client(mut self, client_peer: &'a str) -> Self {
        self.client_peer = client_peer;
        self
    }

    pub fn with_jump_limit(mut self, limit: usize) -> Self {
        self.max_decision_jumps = limit;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub flow_id: String,
    pub status: ExecutionStatus,
    pub current_node: Destination,
    pub data: Data,
    pub actors_who_acted: Vec<ActionActor>,
    pub result: Option<String>,
    pub reason: Option<String>,
    pub keys: BTreeMap<String, Receipt>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub current_node: Destination,
    #[serde(rename = "waiting")]
    pub waiting: Vec<ActionActor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub kind: RecordEventKind,
    #[serde(rename = "actor")]
    pub actor: EventActor,
    pub payload: Json,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransitionOutcome {
    pub new_state: State,
    pub events: Vec<Event>,
    pub effects: Vec<ProducedEffect>,
    pub waiting: Vec<ActionActor>,
    pub repeated: bool,
    pub ends_service: bool,
    pub rule_error: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProducedEffect {
    pub key: String,
    pub no: String,
    #[serde(rename = "indice")]
    pub index: usize,
    #[serde(rename = "efeito")]
    pub effect: Effect,
}

impl ProducedEffect {
    pub fn kind(&self) -> &'static str {
        self.effect.kind()
    }
}

pub fn start(ir: &Ir) -> DomainResult<State> {
    let step = step_by_id(ir, &ir.start)?;
    Ok(State {
        flow_id: ir.flow.id.clone(),
        status: ExecutionStatus::Active,
        current_node: Destination::Step {
            id: step.id.clone(),
        },
        data: Data::new(),
        actors_who_acted: Vec::new(),
        result: None,
        reason: None,
        keys: BTreeMap::new(),
    })
}

pub fn execute_action(
    ir: &Ir,
    state: &State,
    action: &str,
    fields: &Fields,
    actor: ActionActor,
    idempotency_key: Option<&str>,
    context: &Context<'_>,
) -> DomainResult<TransitionOutcome> {
    if state.status != ExecutionStatus::Active {
        return Err(rejection(
            action,
            format!(
                "the execution is {} and does not accept an action; start another flow or read the state",
                state.status
            ),
        ));
    }

    if let Some(key) = idempotency_key
        && let Some(receipt) = state.keys.get(key)
    {
        return Ok(TransitionOutcome {
            new_state: state.clone(),
            events: Vec::new(),
            effects: Vec::new(),
            waiting: receipt.waiting.clone(),
            repeated: true,
            ends_service: false,
            rule_error: false,
        });
    }

    let mut work = state.clone();
    let mut events: Vec<Event> = Vec::new();
    let mut effects: Vec<ProducedEffect> = Vec::new();

    if matches!(
        work.current_node,
        Destination::Decision { .. } | Destination::Component { .. }
    ) {
        let halted = work.current_node.clone();
        let outcome = follow(ir, &mut work, halted, context, &mut events, &mut effects)?;
        if work.status != ExecutionStatus::Active {
            return Ok(halted_result(work, events, effects, outcome.rule_error));
        }
    }

    let step_id = match &work.current_node {
        Destination::Step { id } => id.clone(),
        Destination::Decision { id } => {
            return Err(rejection(
                action,
                format!(
                    "the execution is at decision `{id}`: it must be resolved before the action"
                ),
            ));
        }
        Destination::End { id, .. } => {
            return Err(rejection(
                action,
                format!("the execution reached end `{id}`: there is no action after it"),
            ));
        }
        Destination::Component { id } => {
            return Err(DomainError::IrDivergent {
                flow: ir.flow.id.clone(),
                reason: format!("component `{id}` did not advance to a step"),
            });
        }
    };
    let step = step_by_id(ir, &step_id)?;

    let Some(action_def) = step.actions.iter().find(|candidate| candidate.id == action) else {
        return Err(rejection(
            action,
            format!(
                "step `{}` does not have that action; valid ones: {}",
                step.id,
                action_list(step)
            ),
        ));
    };

    if !step.action_actors.contains(&actor) {
        return Err(rejection(
            action,
            format!(
                "actor `{actor}` does not act in step `{}`; actors: {}",
                step.id,
                actor_list(&step.action_actors)
            ),
        ));
    }

    if let Some(owner) = action_def.actor
        && owner != actor
    {
        return Err(rejection(
            action,
            format!("action `{action}` is restricted to actor `{owner}`"),
        ));
    }

    let validated = match validate_fields(step, fields) {
        Ok(validated) => validated,
        Err(errors) => return Err(invalid_fields(step, errors)),
    };

    let mut recorded = step_data(&work.data, &step.id);
    recorded.extend(validated.clone());
    let mut missing: Vec<String> = action_def
        .requires
        .iter()
        .filter(|field| !preenchido(recorded.get(*field)))
        .map(|field| {
            if step
                .fields
                .iter()
                .any(|declaration| declaration.id == *field)
            {
                format!("action `{action}` requires field `{field}`, which has not been filled yet")
            } else {
                format!(
                    "action `{action}` requires field `{field}`, which step `{}` does not have",
                    step.id
                )
            }
        })
        .collect();
    if !missing.is_empty() {
        missing.sort();
        return Err(invalid_fields(step, missing));
    }

    let mut progress = work.actors_who_acted.clone();
    if !progress.contains(&actor) {
        progress.push(actor);
    }
    sort_actors(&mut progress);

    let mut waiting: Vec<ActionActor> = required_actors(step)
        .into_iter()
        .filter(|required_actor| !progress.contains(required_actor))
        .collect();
    sort_actors(&mut waiting);

    let decisive = destination_reaches_end(ir, &action_def.goes_to);
    let advances = decisive || waiting.is_empty();

    let author = event_actor(actor);
    if !validated.is_empty() {
        events.push(Event {
            kind: RecordEventKind::FieldsFilled,
            actor: author,
            payload: json!({ "step": step.id, "fields": validated }),
        });
    }
    events.push(Event {
        kind: RecordEventKind::ActionExecuted,
        actor: author,
        payload: json!({
            "step": step.id,
            "action": action,
            "destination": action_def.goes_to,
            "partial": !advances,
            "waiting": waiting,
        }),
    });

    let mut new_state = work;
    new_state
        .data
        .insert(step.id.clone(), Json::Object(recorded));

    let mut ends_service = false;
    let mut rule_error = false;
    let result_waiting = if advances {
        let action_node = format!("action:{}.{action}", step.id);
        for effect in declared_effects(
            ir,
            &action_def.effects,
            action_node,
            &new_state.data,
            context,
        )? {
            events.push(effect_event(&effect));
            effects.push(effect);
        }
        events.push(Event {
            kind: RecordEventKind::StepCompleted,
            actor: EventActor::System,
            payload: json!({ "step": step.id, "action": action }),
        });
        new_state.actors_who_acted = Vec::new();
        let outcome = follow(
            ir,
            &mut new_state,
            action_def.goes_to.clone(),
            context,
            &mut events,
            &mut effects,
        )?;
        ends_service = outcome.ends_service;
        rule_error = outcome.rule_error;
        Vec::new()
    } else {
        new_state.actors_who_acted = progress;
        waiting
    };

    if let Some(key) = idempotency_key {
        new_state.keys.insert(
            key.to_owned(),
            Receipt {
                current_node: new_state.current_node.clone(),
                waiting: result_waiting.clone(),
            },
        );
    }

    Ok(TransitionOutcome {
        new_state,
        events,
        effects,
        waiting: result_waiting,
        repeated: false,
        ends_service,
        rule_error,
    })
}

pub fn abandon(
    state: &State,
    reason: &str,
    actor: ActionActor,
    idempotency_key: Option<&str>,
) -> DomainResult<TransitionOutcome> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(DomainError::Validation {
            field: "reason",
            reason: "abandon needs a reason: it is what stays in the Case history".to_owned(),
        });
    }
    if state.status != ExecutionStatus::Active {
        return Err(DomainError::Conflict {
            entity: "execution",
            id: state.current_node.id().to_owned(),
            reason: format!(
                "the execution is already {} and cannot be abandoned",
                state.status
            ),
        });
    }
    if let Some(key) = idempotency_key
        && let Some(receipt) = state.keys.get(key)
    {
        return Ok(TransitionOutcome {
            new_state: state.clone(),
            events: Vec::new(),
            effects: Vec::new(),
            waiting: receipt.waiting.clone(),
            repeated: true,
            ends_service: false,
            rule_error: false,
        });
    }

    let no = state.current_node.id().to_owned();
    let mut new_state = state.clone();
    new_state.status = ExecutionStatus::Abandoned;
    new_state.reason = Some(reason.to_owned());
    new_state.actors_who_acted = Vec::new();

    let events = vec![Event {
        kind: RecordEventKind::ExecutionAbandoned,
        actor: event_actor(actor),
        payload: json!({ "reason": reason, "no": no }),
    }];

    if let Some(key) = idempotency_key {
        new_state.keys.insert(
            key.to_owned(),
            Receipt {
                current_node: new_state.current_node.clone(),
                waiting: Vec::new(),
            },
        );
    }

    Ok(TransitionOutcome {
        new_state,
        events,
        effects: Vec::new(),
        waiting: Vec::new(),
        repeated: false,
        ends_service: false,
        rule_error: false,
    })
}

pub fn entry_effects(
    ir: &Ir,
    step_id: &str,
    data: &Data,
    context: &Context<'_>,
) -> DomainResult<Vec<ProducedEffect>> {
    let step = step_by_id(ir, step_id)?;
    step_effects(ir, step, data, context)
}

#[derive(Debug, Clone, Default)]
struct Outcome {
    ends_service: bool,
    rule_error: bool,
}

fn follow(
    ir: &Ir,
    state: &mut State,
    mut destination: Destination,
    context: &Context<'_>,
    events: &mut Vec<Event>,
    effects: &mut Vec<ProducedEffect>,
) -> DomainResult<Outcome> {
    let mut jumps = 0usize;
    let mut visited: Vec<String> = Vec::new();
    let mut visited_components: Vec<String> = Vec::new();

    loop {
        match destination.clone() {
            Destination::Step { id } => {
                let step = step_by_id(ir, &id)?;
                state.current_node = Destination::Step { id: id.clone() };
                state.actors_who_acted = Vec::new();
                events.push(Event {
                    kind: RecordEventKind::StepEntered,
                    actor: EventActor::System,
                    payload: json!({ "step": id }),
                });
                let entered_effects = step_effects(ir, step, &state.data, context)?;
                for effect in entered_effects {
                    events.push(effect_event(&effect));
                    effects.push(effect);
                }
                return Ok(Outcome::default());
            }
            Destination::Decision { id } => {
                let decision = decision_by_id(ir, &id)?;
                if visited.contains(&id) {
                    let path = format!("{} → {id}", visited.join(" → "));
                    let reason = format!(
                        "decision cycle: {path}; the execution stopped so it does not repeat the path (publication refuses this cycle with FLX23)"
                    );
                    return Ok(stop_with_failure(
                        state,
                        Destination::Decision { id },
                        reason,
                        events,
                        false,
                    ));
                }
                visited.push(id.clone());
                jumps += 1;
                if jumps > context.max_decision_jumps {
                    let reason = format!(
                        "the execution passed {} chained decisions (flows.max_decision_jumps); the flow structure looped",
                        context.max_decision_jumps
                    );
                    return Ok(stop_with_failure(
                        state,
                        Destination::Decision { id },
                        reason,
                        events,
                        false,
                    ));
                }
                let choice = match context.evaluator.evaluate(&decision.condition, &state.data) {
                    Ok(choice) => choice,
                    Err(error) => {
                        return Ok(stop_with_failure(
                            state,
                            Destination::Decision { id },
                            error.to_string(),
                            events,
                            true,
                        ));
                    }
                };
                let branch = if choice {
                    decision.then.clone()
                } else {
                    decision.otherwise.clone()
                };
                events.push(Event {
                    kind: RecordEventKind::DecisionResolved,
                    actor: EventActor::System,
                    payload: json!({ "decision": id, "result": choice, "destination": branch }),
                });
                destination = branch;
            }
            Destination::Component { id } => {
                let component = component_by_id(ir, &id)?;
                if visited_components.contains(&id) {
                    let path = format!("{} → {id}", visited_components.join(" → "));
                    let reason = format!(
                        "component cycle: {path}; the execution stopped so it does not repeat the path (publication refuses this cycle with FLX35)"
                    );
                    return Ok(stop_with_failure(
                        state,
                        Destination::Component { id },
                        reason,
                        events,
                        false,
                    ));
                }
                visited_components.push(id.clone());
                state.current_node = Destination::Component { id: id.clone() };
                let Component::SendDocument {
                    id: component_id,
                    name: _,
                    document,
                    message,
                    values,
                    goes_to,
                } = component;
                let produced =
                    send_document_effect(ir, &state.data, component_id, document, message, values);
                events.push(effect_event(&produced));
                effects.push(produced);
                destination = goes_to.clone();
            }
            Destination::End {
                id,
                result,
                ends_service,
            } => {
                state.status = ExecutionStatus::Completed;
                state.result = result.clone();
                state.current_node = Destination::End {
                    id: id.clone(),
                    result: result.clone(),
                    ends_service,
                };
                events.push(Event {
                    kind: RecordEventKind::ExecutionCompleted,
                    actor: EventActor::System,
                    payload: json!({
                        "end": id,
                        "result": result,
                        "closes_service": ends_service,
                    }),
                });
                return Ok(Outcome {
                    ends_service,
                    rule_error: false,
                });
            }
        }
    }
}

fn stop_with_failure(
    state: &mut State,
    no: Destination,
    reason: String,
    events: &mut Vec<Event>,
    rule_error: bool,
) -> Outcome {
    state.status = ExecutionStatus::Failed;
    state.reason = Some(reason.clone());
    state.actors_who_acted = Vec::new();
    state.current_node = no;
    events.push(Event {
        kind: RecordEventKind::ExecutionFailed,
        actor: EventActor::System,
        payload: json!({ "no": state.current_node.id(), "reason": reason }),
    });
    Outcome {
        ends_service: false,
        rule_error,
    }
}

fn halted_result(
    state: State,
    events: Vec<Event>,
    effects: Vec<ProducedEffect>,
    rule_error: bool,
) -> TransitionOutcome {
    TransitionOutcome {
        new_state: state,
        events,
        effects,
        waiting: Vec::new(),
        repeated: false,
        ends_service: false,
        rule_error,
    }
}

fn step_effects(
    ir: &Ir,
    step: &Step,
    data: &Data,
    context: &Context<'_>,
) -> DomainResult<Vec<ProducedEffect>> {
    declared_effects(
        ir,
        &step.on_enter,
        format!("step:{}", step.id),
        data,
        context,
    )
}

fn declared_effects(
    ir: &Ir,
    declarations: &[Effect],
    no: String,
    data: &Data,
    context: &Context<'_>,
) -> DomainResult<Vec<ProducedEffect>> {
    let mut produced = Vec::with_capacity(declarations.len());
    for (index, declaration) in declarations.iter().enumerate() {
        let effect = match declaration {
            Effect::MessageToCustomer { text } => Effect::MessageToCustomer {
                text: interpolate(text, data, context),
            },
            Effect::NotifyWhatsApp { to, message } => Effect::NotifyWhatsApp {
                to: to.clone(),
                message: interpolate(message, data, context),
            },
            Effect::Forward { department } => Effect::Forward {
                department: department.clone(),
            },
            Effect::SyncCalendar {
                operation,
                start,
                end,
                title,
                location,
                executor,
            } => Effect::SyncCalendar {
                operation: operation.clone(),
                start: start
                    .as_deref()
                    .map(|text| interpolate(text, data, context)),
                end: end.as_deref().map(|text| interpolate(text, data, context)),
                title: title
                    .as_deref()
                    .map(|text| interpolate(text, data, context)),
                location: location
                    .as_deref()
                    .map(|text| interpolate(text, data, context)),
                executor: executor
                    .as_deref()
                    .map(|text| interpolate(text, data, context)),
            },
            Effect::SendDocument { .. } => {
                return Err(DomainError::IrDivergent {
                    flow: ir.flow.id.clone(),
                    reason: "`send_document` is created by the engine at a component and cannot be declared in effects".to_owned(),
                });
            }
        };
        produced.push(ProducedEffect {
            key: format!("{no}/{index}"),
            no: no.clone(),
            index,
            effect,
        });
    }
    Ok(produced)
}

fn component_by_id<'a>(ir: &'a Ir, id: &str) -> DomainResult<&'a Component> {
    ir.components
        .iter()
        .find(|component| component.id() == id)
        .ok_or_else(|| DomainError::IrDivergent {
            flow: ir.flow.id.clone(),
            reason: format!("component `{id}` does not exist in the flow structure"),
        })
}

fn destination_reaches_end(ir: &Ir, destination: &Destination) -> bool {
    let mut current = destination;
    let mut seen: Vec<&str> = Vec::new();
    loop {
        match current {
            Destination::End { .. } => return true,
            Destination::Component { id } => {
                if seen.contains(&id.as_str()) {
                    return false;
                }
                seen.push(id.as_str());
                let Some(component) = ir.components.iter().find(|component| component.id() == id)
                else {
                    return false;
                };
                current = component.goes_to();
            }
            _ => return false,
        }
    }
}

fn send_document_effect(
    ir: &Ir,
    data: &Data,
    component: &str,
    document: &str,
    message: &Option<String>,
    values: &[DocumentValue],
) -> ProducedEffect {
    let resolved = resolve_document_values(ir, data, values);
    let payload = send_document_payload_json(component, document, message.as_deref(), &resolved);
    let digest = sha256_of_source(&payload);
    let effect = Effect::SendDocument {
        component: component.to_owned(),
        document: document.to_owned(),
        message: message.clone(),
        values: resolved,
    };
    ProducedEffect {
        key: format!("component:{component}:{}", &digest[..16]),
        no: format!("component:{component}"),
        index: 0,
        effect,
    }
}

fn resolve_document_values(
    ir: &Ir,
    data: &Data,
    values: &[DocumentValue],
) -> BTreeMap<String, DocumentFieldValue> {
    values
        .iter()
        .map(|value| {
            (
                value.field.clone(),
                resolve_document_value(ir, data, &value.source),
            )
        })
        .collect()
}

fn resolve_document_value(ir: &Ir, data: &Data, source: &DocumentSource) -> DocumentFieldValue {
    match source {
        DocumentSource::Collected { path } => collected_document_value(ir, data, path),
        DocumentSource::CollectedEquals { path, value } => {
            let collected = collected_source(ir, data, path);
            match collected {
                Some((_, actual)) => DocumentFieldValue::Mark {
                    value: canonical_text(actual).as_deref() == Some(value.as_str()),
                },
                None => DocumentFieldValue::Blank,
            }
        }
        DocumentSource::Fixed { value } => DocumentFieldValue::Text {
            value: value.clone(),
        },
        DocumentSource::FixedMark { value } => DocumentFieldValue::Mark { value: *value },
        DocumentSource::Blank => DocumentFieldValue::Blank,
    }
}

fn collected_source<'a>(ir: &Ir, data: &'a Data, path: &str) -> Option<(FieldKind, &'a Json)> {
    let (step_id, field_id) = path.split_once('.')?;
    let step = ir.steps.iter().find(|step| step.id == step_id)?;
    let field = step.fields.iter().find(|field| field.id == field_id)?;
    let value = data.get(step_id)?.get(field_id)?;
    if !preenchido(Some(value)) {
        return None;
    }
    Some((field.kind, value))
}

fn collected_document_value(ir: &Ir, data: &Data, path: &str) -> DocumentFieldValue {
    let Some((kind, value)) = collected_source(ir, data, path) else {
        return DocumentFieldValue::Blank;
    };
    match kind {
        FieldKind::Text | FieldKind::Option => match canonical_text(value) {
            Some(text) => DocumentFieldValue::Text { value: text },
            None => DocumentFieldValue::Blank,
        },
        FieldKind::Data => match canonical_text(value) {
            Some(text) => {
                let date = text.split('T').next().unwrap_or(&text);
                DocumentFieldValue::Date {
                    value: date.get(..10).unwrap_or(date).to_owned(),
                }
            }
            None => DocumentFieldValue::Blank,
        },
        FieldKind::Number => match canonical_text(value) {
            Some(text) => DocumentFieldValue::Number { value: text },
            None => DocumentFieldValue::Blank,
        },
        FieldKind::Boolean => match value {
            Json::Bool(flag) => DocumentFieldValue::YesNo { value: *flag },
            _ => DocumentFieldValue::Blank,
        },
        FieldKind::Attachment => DocumentFieldValue::Blank,
    }
}

fn effect_event(effect: &ProducedEffect) -> Event {
    Event {
        kind: RecordEventKind::EffectCreated,
        actor: EventActor::System,
        payload: json!({ "key": effect.key, "kind": effect.kind(), "node": effect.no }),
    }
}

fn interpolate(text: &str, data: &Data, context: &Context<'_>) -> String {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(opening) = rest.find('{') {
        output.push_str(&rest[..opening]);
        let after = &rest[opening + 1..];
        match after.find('}') {
            Some(end) => {
                output.push_str(&variable_value(&after[..end], data, context));
                rest = &after[end + 1..];
            }
            None => {
                output.push_str(&rest[opening..]);
                rest = "";
            }
        }
    }
    output.push_str(rest);
    output
}

fn variable_value(name: &str, data: &Data, context: &Context<'_>) -> String {
    match name.trim() {
        "case.id" => context.case_id.to_owned(),
        "client.peer" => context.client_peer.to_owned(),
        name => match name.split_once('.') {
            Some((step, field)) => data
                .get(step)
                .and_then(|values| values.get(field))
                .and_then(canonical_text)
                .unwrap_or_default(),
            None => String::new(),
        },
    }
}

fn decision_by_id<'a>(ir: &'a Ir, id: &str) -> DomainResult<&'a Decision> {
    ir.decisions
        .iter()
        .find(|decision| decision.id == id)
        .ok_or_else(|| DomainError::IrDivergent {
            flow: ir.flow.id.clone(),
            reason: format!("decision `{id}` does not exist in the flow structure"),
        })
}

pub fn required_actors(step: &Step) -> Vec<ActionActor> {
    let mut required: Vec<ActionActor> = Vec::new();
    for action in &step.actions {
        if matches!(action.goes_to, Destination::End { .. }) {
            continue;
        }
        let Some(actor) = action.actor else {
            continue;
        };
        if !required.contains(&actor) {
            required.push(actor);
        }
    }
    sort_actors(&mut required);
    required
}

pub fn missing_fields(step: &Step, data: &Data) -> Vec<String> {
    let recorded = step_data(data, &step.id);
    step.fields
        .iter()
        .filter(|field| field.required && !preenchido(recorded.get(&field.id)))
        .map(|field| field.id.clone())
        .collect()
}

pub fn step_data(data: &Data, step: &str) -> Fields {
    match data.get(step) {
        Some(Json::Object(map)) => map.clone(),
        _ => Fields::new(),
    }
}

fn step_by_id<'a>(ir: &'a Ir, id: &str) -> DomainResult<&'a Step> {
    ir.steps
        .iter()
        .find(|step| step.id == id)
        .ok_or_else(|| DomainError::IrDivergent {
            flow: ir.flow.id.clone(),
            reason: format!("step `{id}` does not exist in the flow structure"),
        })
}

fn rejection(action: &str, reason: String) -> DomainError {
    DomainError::InvalidAction {
        action: action.to_owned(),
        reason,
    }
}

fn invalid_fields(step: &Step, errors: Vec<String>) -> DomainError {
    DomainError::InvalidStepFields {
        step: step.id.clone(),
        errors,
    }
}

fn sort_actors(actors: &mut [ActionActor]) {
    actors.sort_by_key(|actor| actor.as_text());
}

fn event_actor(actor: ActionActor) -> EventActor {
    match actor {
        ActionActor::Agent => EventActor::Agent,
        ActionActor::Attendant => EventActor::Attendant,
    }
}

fn validate_fields(step: &Step, fields: &Fields) -> Result<Fields, Vec<String>> {
    let mut validated = Fields::new();
    let mut errors: Vec<String> = Vec::new();
    for (key, value) in fields {
        let Some(field) = step.fields.iter().find(|candidate| candidate.id == *key) else {
            errors.push(field_outside_step(step, key));
            continue;
        };
        match validate_value(field, value) {
            Ok(normalized) => {
                validated.insert(key.clone(), normalized);
            }
            Err(reason) => errors.push(format!("{key}: {reason}")),
        }
    }
    if errors.is_empty() {
        Ok(validated)
    } else {
        errors.sort();
        Err(errors)
    }
}

fn validate_value(field: &Field, value: &Json) -> Result<Json, String> {
    if value.is_null() {
        return if field.required {
            Err("is required and does not accept an empty value".to_owned())
        } else {
            Ok(Json::Null)
        };
    }
    match field.kind {
        FieldKind::Text => match value {
            Json::String(text) => {
                let clean = text.trim();
                if field.required && clean.is_empty() {
                    return Err("is required and came empty".to_owned());
                }
                Ok(Json::String(clean.to_owned()))
            }
            other => Err(expected_type("text", other)),
        },
        FieldKind::Number => match value {
            Json::Number(_) => Ok(value.clone()),
            other => Err(expected_type("a number", other)),
        },
        FieldKind::Data => match value {
            Json::String(text) if valid_iso_date(text.trim()) => {
                Ok(Json::String(text.trim().to_owned()))
            }
            Json::String(text) => Err(format!(
                "expected an ISO 8601 date (`YYYY-MM-DD` or `YYYY-MM-DDTHH:MM:SS-03:00`) and got `{text}`"
            )),
            other => Err(expected_type("a date in ISO 8601 text", other)),
        },
        FieldKind::Boolean => match value {
            Json::Bool(_) => Ok(value.clone()),
            other => Err(expected_type("a boolean (`true`/`false`)", other)),
        },
        FieldKind::Option => match value {
            Json::String(text) => {
                let clean = text.trim();
                if field.options.iter().any(|option| option == clean) {
                    Ok(Json::String(clean.to_owned()))
                } else {
                    Err(format!(
                        "expected one of the options: {}",
                        option_list(field)
                    ))
                }
            }
            other => Err(expected_type("one of the options as text", other)),
        },
        FieldKind::Attachment => match value {
            Json::Object(map) if matches!(map.get("name"), Some(Json::String(name)) if !name.trim().is_empty()) => {
                Ok(value.clone())
            }
            Json::Object(_) => {
                Err("expected an attachment with the file name in `name`".to_owned())
            }
            other => Err(expected_type(
                "an attachment (`{name, kind, tamanho}`)",
                other,
            )),
        },
    }
}

fn expected_type(expected: &str, value: &Json) -> String {
    format!("expected {expected} and got {}", json_kind(value))
}

fn json_kind(value: &Json) -> &'static str {
    match value {
        Json::Null => "null",
        Json::Bool(_) => "a boolean",
        Json::Number(_) => "a number",
        Json::String(_) => "text",
        Json::Array(_) => "a list",
        Json::Object(_) => "an object",
    }
}

fn field_outside_step(step: &Step, key: &str) -> String {
    let mut message = format!(
        "`{key}` is not a field of step `{}`; the fields of this step are: {}",
        step.id,
        field_list(step)
    );
    if key.contains('.') {
        message.push_str(" (give only the field name, without the step prefix)");
    }
    message
}

fn action_list(step: &Step) -> String {
    if step.actions.is_empty() {
        return "none (the step has no exit)".to_owned();
    }
    step.actions
        .iter()
        .map(|action| format!("`{}`", action.id))
        .collect::<Vec<_>>()
        .join(", ")
}

fn field_list(step: &Step) -> String {
    if step.fields.is_empty() {
        return "none".to_owned();
    }
    step.fields
        .iter()
        .map(|field| format!("`{}`", field.id))
        .collect::<Vec<_>>()
        .join(", ")
}

fn option_list(field: &Field) -> String {
    field
        .options
        .iter()
        .map(|option| format!("`{option}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn actor_list(actors: &[ActionActor]) -> String {
    if actors.is_empty() {
        return "none".to_owned();
    }
    actors
        .iter()
        .map(|actor| format!("`{actor}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn valid_iso_date(text: &str) -> bool {
    if !text.is_ascii() || text.len() < 10 {
        return false;
    }
    let (data, rest) = text.split_at(10);
    if !valid_date(data) {
        return false;
    }
    match rest.strip_prefix('T') {
        None => rest.is_empty(),
        Some(time) => valid_time(time),
    }
}

fn valid_date(data: &str) -> bool {
    let parts: Vec<&str> = data.split('-').collect();
    let [year, month, day] = parts.as_slice() else {
        return false;
    };
    if year.len() != 4 || month.len() != 2 || day.len() != 2 {
        return false;
    }
    if !digits(year) || !digits(month) || !digits(day) {
        return false;
    }
    let month = month.parse::<u32>().unwrap_or(0);
    let day = day.parse::<u32>().unwrap_or(0);
    (1..=12).contains(&month) && (1..=31).contains(&day)
}

fn valid_time(time: &str) -> bool {
    let (clock, zone) = match time.find(['Z', '+', '-']) {
        Some(position) => time.split_at(position),
        None => (time, ""),
    };
    let (hms, fraction) = match clock.split_once('.') {
        Some((hms, fraction)) => (hms, Some(fraction)),
        None => (clock, None),
    };
    let parts: Vec<&str> = hms.split(':').collect();
    let (h, m, s) = match parts.as_slice() {
        [h, m] => (*h, *m, None),
        [h, m, s] => (*h, *m, Some(*s)),
        _ => return false,
    };
    let within = |text: &str, cap: u32| {
        text.len() == 2 && digits(text) && text.parse::<u32>().is_ok_and(|value| value <= cap)
    };
    if !within(h, 23) || !within(m, 59) {
        return false;
    }
    if let Some(second) = s
        && !within(second, 59)
    {
        return false;
    }
    if let Some(fraction) = fraction
        && !digits(fraction)
    {
        return false;
    }
    match zone {
        "" | "Z" => true,
        text if text.starts_with('+') || text.starts_with('-') => {
            let parts: Vec<&str> = text[1..].split(':').collect();
            let [zone_hour, zone_minute] = parts.as_slice() else {
                return false;
            };
            within(zone_hour, 23) && within(zone_minute, 59)
        }
        _ => false,
    }
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

pub(crate) fn calendar_instant(text: &str) -> Option<i64> {
    if !text.is_ascii() {
        return None;
    }
    let (date, rest) = text.split_once('T')?;
    let (year, month, day) = calendar_date(date)?;
    let (seconds, offset) = calendar_time(rest)?;
    let days = days_from_civil(year, month, day);
    Some(days * 86_400 + seconds - offset)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CalendarIssue {
    MissingStart,
    MalformedStart,
    MalformedEnd,
    EndNotAfterStart,
}

pub(crate) fn calendar_window_issue(
    operation: &str,
    start: Option<&str>,
    end: Option<&str>,
) -> Option<CalendarIssue> {
    if !matches!(operation, "create" | "update") {
        return None;
    }
    let start = match start.map(str::trim).filter(|value| !value.is_empty()) {
        Some(start) => start,
        None => return Some(CalendarIssue::MissingStart),
    };
    let start_instant = if start.contains('{') {
        None
    } else {
        match calendar_instant(start) {
            Some(instant) => Some(instant),
            None => return Some(CalendarIssue::MalformedStart),
        }
    };
    let end = end.map(str::trim).filter(|value| !value.is_empty())?;
    let end_instant = if end.contains('{') {
        None
    } else {
        match calendar_instant(end) {
            Some(instant) => Some(instant),
            None => return Some(CalendarIssue::MalformedEnd),
        }
    };
    if let (Some(start), Some(end)) = (start_instant, end_instant)
        && end <= start
    {
        return Some(CalendarIssue::EndNotAfterStart);
    }
    None
}

fn calendar_date(date: &str) -> Option<(i64, i64, i64)> {
    let (year, month, day) = {
        let mut parts = date.split('-');
        let year = parts.next()?;
        let month = parts.next()?;
        let day = parts.next()?;
        if parts.next().is_some() {
            return None;
        }
        (year, month, day)
    };
    let number = |text: &str, size: usize| -> Option<i64> {
        if text.len() != size || !digits(text) {
            return None;
        }
        text.parse().ok()
    };
    let year = number(year, 4)?;
    let month = number(month, 2)?;
    let day = number(day, 2)?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some((year, month, day))
}

fn calendar_time(rest: &str) -> Option<(i64, i64)> {
    let (clock, offset) = match rest.strip_suffix('Z') {
        Some(clock) => (clock, 0),
        None => {
            let position = rest.rfind(['+', '-'])?;
            let (clock, zone) = rest.split_at(position);
            let sign = if zone.starts_with('-') { -1 } else { 1 };
            let (hour, minute) = zone.get(1..)?.split_once(':')?;
            if hour.len() != 2 || minute.len() != 2 || !digits(hour) || !digits(minute) {
                return None;
            }
            let hour: i64 = hour.parse().ok()?;
            let minute: i64 = minute.parse().ok()?;
            if hour > 23 || minute > 59 {
                return None;
            }
            (clock, sign * (hour * 3_600 + minute * 60))
        }
    };
    let (hms, fraction) = match clock.split_once('.') {
        Some((hms, fraction)) => (hms, Some(fraction)),
        None => (clock, None),
    };
    if let Some(fraction) = fraction
        && !digits(fraction)
    {
        return None;
    }
    let parts: Vec<&str> = hms.split(':').collect();
    let (hour, minute, second) = match parts.as_slice() {
        [hour, minute] => (*hour, *minute, "00"),
        [hour, minute, second] => (*hour, *minute, *second),
        _ => return None,
    };
    let two = |text: &str| -> Option<i64> {
        if text.len() != 2 || !digits(text) {
            return None;
        }
        text.parse().ok()
    };
    let hour = two(hour)?;
    let minute = two(minute)?;
    let second = two(second)?;
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    Some((hour * 3_600 + minute * 60 + second, offset))
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_prime = (month + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_date_accepts_documented_forms() {
        for text in [
            "2026-01-01",
            "2026-11-22T14:42",
            "2026-11-22T14:42:09",
            "2026-11-22T14:42:09Z",
            "2026-11-22T14:42:09-03:00",
            "2026-11-22T14:42:09.123+00:00",
        ] {
            assert!(valid_iso_date(text), "recusou `{text}`");
        }
    }

    #[test]
    fn iso_date_rejects_non_iso() {
        for text in [
            "22/11/2026",
            "2026-11",
            "2026-13-01",
            "2026-00-10",
            "2026-01-32",
            "2026-01-01T24:00",
            "2026-01-01T10:61",
            "2026-01-01T10:00:61",
            "2026-01-01 10:00",
            "2026-01-01T10:00+3:00",
            "2026-01-01x",
            "ontem",
            "",
        ] {
            assert!(!valid_iso_date(text), "aceitou `{text}`");
        }
    }

    #[test]
    fn calendar_instant_requires_full_datetime_with_offset() {
        for text in [
            "2026-11-22T14:42:00-03:00",
            "2026-11-22T14:42:00Z",
            "2026-11-22T14:42:00.500+00:00",
            "2026-11-22T14:42-03:00",
            "2027-01-10T18:00:00+05:30",
        ] {
            assert!(
                calendar_instant(text).is_some(),
                "recusou o instante `{text}`"
            );
        }
        for text in [
            "2026-11-22",
            "2026-11-22T14:42:00",
            "2026-11-22T24:00:00-03:00",
            "2026-13-01T10:00:00-03:00",
            "2026-11-22T14:42:00-3:00",
            "22/11/2026 14:42",
            "",
        ] {
            assert!(calendar_instant(text).is_none(), "aceitou `{text}`");
        }
    }

    #[test]
    fn calendar_instant_compares_offsets() {
        let local = calendar_instant("2026-11-22T14:42:00-03:00").expect("instante location");
        let utc = calendar_instant("2026-11-22T17:42:00Z").expect("instante UTC");
        assert_eq!(local, utc, "the same instant in different time zones");
        let earlier = calendar_instant("2026-11-22T14:41:59-03:00").expect("instante anterior");
        assert!(earlier < local);
    }

    #[test]
    fn json_kind_describes_input() {
        assert_eq!(json_kind(&json!("x")), "text");
        assert_eq!(json_kind(&json!(1)), "a number");
        assert_eq!(json_kind(&json!(true)), "a boolean");
        assert_eq!(json_kind(&json!([])), "a list");
        assert_eq!(json_kind(&json!({})), "an object");
        assert_eq!(json_kind(&Json::Null), "null");
    }

    #[test]
    fn field_errors_follow_alphabetical_order_not_map_order() {
        let step = Step {
            id: "cadastro".to_owned(),
            name: "Cadastro".to_owned(),
            instruction: None,
            action_actors: vec![ActionActor::Agent],
            fields: Vec::new(),
            actions: Vec::new(),
            on_enter: Vec::new(),
        };
        let mut fields = Fields::new();
        for key in ["zeta", "alfa", "meio"] {
            fields.insert(key.to_owned(), json!("x"));
        }

        let errors = validate_fields(&step, &fields).expect_err("the step has no field");
        assert_eq!(errors.len(), 3);
        assert!(errors[0].starts_with("`alfa`"), "{errors:?}");
        assert!(errors[1].starts_with("`meio`"), "{errors:?}");
        assert!(errors[2].starts_with("`zeta`"), "{errors:?}");
    }

    #[test]
    fn step_data_ignores_non_objects() {
        let mut data = Data::new();
        data.insert("collect".to_owned(), json!({ "cep": "20000-000" }));
        data.insert("quebrada".to_owned(), json!("not a map"));
        assert_eq!(
            step_data(&data, "collect").get("cep"),
            Some(&json!("20000-000"))
        );
        assert!(step_data(&data, "quebrada").is_empty());
        assert!(step_data(&data, "ausente").is_empty());
    }
}
