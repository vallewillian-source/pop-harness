use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use poph_core::llm::Tool;
use poph_flows::engine::{self, Context as ContextEngine, State as StateEngine, execute_action};
use poph_flows::ir::{Destination, Effect, Ir};
use poph_flows::locales::FlowsText;
use poph_flows::prompt::document_label;
use poph_store::{Case, Execution, Store, StoreError, TransitionExtras};
use poph_types::{ActionActor, FlowsConfig, PromptLocale, RecordStatus};
use serde_json::{Map, Value};

use super::flow::{self, AdjustmentsFlow, Initiator};
use super::tools::{DefaultRegistry, InternalTool, ToolContext, ToolFuture};
use crate::flows_transition::transition_engine;
use crate::locales::ToolsText;

pub const NAME_RUN_ACTION: &str = "fluxo_executar_acao";
pub const NAME_ABANDON: &str = "fluxo_abandonar";
pub const NAME_START: &str = flow::NAME_TOOL_START;
pub const NAME_CLOSE: &str = "atendimento_encerrar";

pub fn is_flow_tool(name: &str) -> bool {
    matches!(name, NAME_RUN_ACTION | NAME_ABANDON | NAME_START)
}

#[derive(Clone)]
struct FlowTurn {
    store: Arc<Store>,
    adjustments: AdjustmentsFlow,
}

pub fn register(
    registration: DefaultRegistry,
    store: Arc<Store>,
    config: &FlowsConfig,
) -> DefaultRegistry {
    register_with(registration, store, AdjustmentsFlow::of_config(config))
}

pub fn register_with(
    registration: DefaultRegistry,
    store: Arc<Store>,
    adjustments: AdjustmentsFlow,
) -> DefaultRegistry {
    if !adjustments.active() {
        return registration;
    }
    let common = FlowTurn { store, adjustments };
    registration
        .with(Arc::new(RunAction(common.clone())) as Arc<dyn InternalTool>)
        .with(Arc::new(Abandon(common.clone())) as Arc<dyn InternalTool>)
        .with(Arc::new(Start(common)) as Arc<dyn InternalTool>)
}

pub fn register_closure(registration: DefaultRegistry, store: Arc<Store>) -> DefaultRegistry {
    registration.with(Arc::new(CloseService(store)) as Arc<dyn InternalTool>)
}

struct CloseService(Arc<Store>);

fn close_parameters() -> Value {
    serde_json::json!({"type":"object", "properties":{"reason":{"type":"string"}},
        "required":["reason"], "additionalProperties":false})
}

impl InternalTool for CloseService {
    fn name(&self) -> &'static str {
        NAME_CLOSE
    }
    fn description(&self) -> &'static str {
        ToolsText::of(PromptLocale::En).close_service_description
    }
    fn parameters(&self) -> Value {
        close_parameters()
    }
    fn definition(&self, locale: PromptLocale) -> Tool {
        Tool {
            name: self.name().to_owned(),
            description: ToolsText::of(locale).close_service_description.to_owned(),
            parameters: close_parameters(),
        }
    }
    fn run(&self, context: ToolContext, arguments: Value) -> ToolFuture {
        let store = Arc::clone(&self.0);
        Box::pin(async move {
            let text = ToolsText::of(context.locale);
            let reason = text_required(&arguments, "reason", text)?;
            match store.conversations().close_by_agent(
                context.org,
                context.conversation,
                context.agent,
                reason,
            ) {
                Ok(true) => Ok(text.close_service_done.to_owned()),
                Ok(false) => Ok(text.close_service_already.to_owned()),
                Err(_) => Err(text.close_service_failure.to_owned()),
            }
        })
    }
}

struct RunAction(FlowTurn);

fn action_parameters(locale: PromptLocale) -> serde_json::Value {
    let text = ToolsText::of(locale);
    serde_json::json!({
        "type": "object",
        "properties": {
            "action": {
                "type": "string",
                "description": text.flow_action_parameter_action
            },
            "fields": {
                "type": "object",
                "description": text.flow_action_parameter_fields
            },
            "idempotency_key": {
                "type": "string",
                "description": text.flow_action_parameter_key
            }
        },
        "required": ["action"],
        "additionalProperties": false
    })
}

impl InternalTool for RunAction {
    fn name(&self) -> &'static str {
        NAME_RUN_ACTION
    }

    fn description(&self) -> &'static str {
        ToolsText::of(PromptLocale::En).flow_action_description
    }

    fn parameters(&self) -> serde_json::Value {
        action_parameters(PromptLocale::En)
    }

    fn definition(&self, locale: PromptLocale) -> Tool {
        Tool {
            name: NAME_RUN_ACTION.to_owned(),
            description: ToolsText::of(locale).flow_action_description.to_owned(),
            parameters: action_parameters(locale),
        }
    }

    fn run(&self, context: ToolContext, arguments: Value) -> ToolFuture {
        let common = self.0.clone();
        Box::pin(async move { common.run_action(context, arguments) })
    }
}

impl FlowTurn {
    fn run_action(&self, context: ToolContext, arguments: Value) -> Result<String, String> {
        let text = ToolsText::of(context.locale);
        let action = text_required(&arguments, "action", text)?;
        let fields = fields_argument(&arguments, text)?;
        let informed = key_optional(&arguments, text)?;
        let (case, execution) = self.case_execution(&context, text)?;
        let key = informed.unwrap_or_else(|| {
            key_derived(
                &execution,
                &execution.current_node,
                &action,
                &Value::Object(fields.clone()),
            )
        });
        if let Some(state) = self.repetition_already_applied(&context, &execution, &key, text)? {
            return Ok(format!("{}\n{}", text.flow_already_recorded, state));
        }
        let load = match flow::load_for_act(&self.adjustments, &self.store, context.org, &execution)
        {
            Some(load) => load,
            None => return Err(could_not_read_the_flow(text)),
        };
        let text_of_case = case.id.to_string();
        let mut engine_context = ContextEngine::new(&load.evaluator)
            .with_case(&text_of_case)
            .with_jump_limit(self.adjustments.jumps());
        if let Some(peer) = case.external_peer.as_deref() {
            engine_context = engine_context.with_client(peer);
        }
        let result = execute_action(
            &load.ir,
            &load.state,
            &action,
            &fields,
            ActionActor::Agent,
            Some(&key),
            &engine_context,
        )
        .map_err(|error| {
            format!(
                "error: {error}\n{}",
                describe(&load.ir, &load.state, text, context.locale)
            )
        })?;
        let stored = self
            .store
            .executions()
            .apply_transition(
                context.org,
                execution.id,
                execution.version,
                &transition_engine(&result),
                &key,
                TransitionExtras {
                    actor_ref: None,
                    closed_by: None,
                    close_reason: None,
                },
            )
            .map_err(|error| error_of_transition(error, &action, text))?;
        Ok(response_of_action(
            &load.ir,
            &load.state,
            &result,
            stored.repeated,
            text,
            context.locale,
        ))
    }

    fn repetition_already_applied(
        &self,
        context: &ToolContext,
        execution: &Execution,
        key: &str,
        text: &ToolsText,
    ) -> Result<Option<String>, String> {
        let applied = self
            .store
            .executions()
            .transition_already_applied(context.org, execution.id, key)
            .map_err(|error| failure_of_read(error, text.flow_read_action_key, text))?;
        if !applied {
            return Ok(None);
        }
        let Some(load) = flow::load_for_act(&self.adjustments, &self.store, context.org, execution)
        else {
            return Ok(Some(String::new()));
        };
        Ok(Some(describe(&load.ir, &load.state, text, context.locale)))
    }

    fn case_execution(
        &self,
        context: &ToolContext,
        text: &ToolsText,
    ) -> Result<(Case, Execution), String> {
        let case = self
            .store
            .cases()
            .by_conversation(context.org, context.conversation)
            .map_err(|error| failure_of_read(error, text.flow_read_case, text))?
            .ok_or_else(|| text.flow_case_missing.to_owned())?;
        if case.status == RecordStatus::Closed {
            return Err(text.flow_service_closed.to_owned());
        }
        let execution = self
            .store
            .executions()
            .active_of_case(context.org, case.id)
            .map_err(|error| failure_of_read(error, text.flow_read_execution, text))?
            .ok_or_else(|| text.flow_none_in_progress.to_owned())?;
        Ok((case, execution))
    }
}

fn abandon_parameters(locale: PromptLocale) -> serde_json::Value {
    let text = ToolsText::of(locale);
    serde_json::json!({
        "type": "object",
        "properties": {
            "reason": {
                "type": "string",
                "description": text.flow_abandon_parameter_reason
            },
            "idempotency_key": {
                "type": "string",
                "description": text.flow_abandon_parameter_key
            }
        },
        "required": ["reason"],
        "additionalProperties": false
    })
}

struct Abandon(FlowTurn);

impl InternalTool for Abandon {
    fn name(&self) -> &'static str {
        NAME_ABANDON
    }

    fn description(&self) -> &'static str {
        ToolsText::of(PromptLocale::En).flow_abandon_description
    }

    fn parameters(&self) -> serde_json::Value {
        abandon_parameters(PromptLocale::En)
    }

    fn definition(&self, locale: PromptLocale) -> Tool {
        Tool {
            name: NAME_ABANDON.to_owned(),
            description: ToolsText::of(locale).flow_abandon_description.to_owned(),
            parameters: abandon_parameters(locale),
        }
    }

    fn run(&self, context: ToolContext, arguments: Value) -> ToolFuture {
        let common = self.0.clone();
        Box::pin(async move { common.run_abandono(context, arguments) })
    }
}

impl FlowTurn {
    fn run_abandono(&self, context: ToolContext, arguments: Value) -> Result<String, String> {
        let text = ToolsText::of(context.locale);
        let reason = text_required(&arguments, "reason", text)?;
        let informed = key_optional(&arguments, text)?;
        let (_case, execution) = self.case_execution(&context, text)?;
        let key = informed.unwrap_or_else(|| {
            key_derived(
                &execution,
                &execution.current_node,
                "abandonar",
                &Value::Null,
            )
        });
        if self
            .store
            .executions()
            .transition_already_applied(context.org, execution.id, &key)
            .map_err(|error| failure_of_read(error, text.flow_read_abandon_key, text))?
        {
            return Ok(text.flow_abandoned_already.to_owned());
        }
        let load = match flow::load_for_act(&self.adjustments, &self.store, context.org, &execution)
        {
            Some(load) => load,
            None => return Err(could_not_read_the_flow(text)),
        };
        let result = engine::abandon(&load.state, &reason, ActionActor::Agent, Some(&key))
            .map_err(|error| format!("error: {error}"))?;
        self.store
            .executions()
            .apply_transition(
                context.org,
                execution.id,
                execution.version,
                &transition_engine(&result),
                &key,
                TransitionExtras {
                    actor_ref: None,
                    closed_by: None,
                    close_reason: None,
                },
            )
            .map_err(|error| error_of_transition(error, "abandonar", text))?;
        Ok(fill(text.flow_abandoned_result, &[&load.ir.flow.name]))
    }
}

fn start_parameters(locale: PromptLocale) -> serde_json::Value {
    let text = ToolsText::of(locale);
    serde_json::json!({
        "type": "object",
        "properties": {
            "flow_id": {
                "type": "string",
                "description": text.flow_start_parameter_id
            }
        },
        "required": ["flow_id"],
        "additionalProperties": false
    })
}

struct Start(FlowTurn);

impl InternalTool for Start {
    fn name(&self) -> &'static str {
        NAME_START
    }

    fn description(&self) -> &'static str {
        ToolsText::of(PromptLocale::En).flow_start_description
    }

    fn parameters(&self) -> serde_json::Value {
        start_parameters(PromptLocale::En)
    }

    fn definition(&self, locale: PromptLocale) -> Tool {
        Tool {
            name: NAME_START.to_owned(),
            description: ToolsText::of(locale).flow_start_description.to_owned(),
            parameters: start_parameters(locale),
        }
    }

    fn run(&self, context: ToolContext, arguments: Value) -> ToolFuture {
        let common = self.0.clone();
        Box::pin(async move { common.run_beginning(context, arguments) })
    }
}

impl FlowTurn {
    fn run_beginning(&self, context: ToolContext, arguments: Value) -> Result<String, String> {
        let text = ToolsText::of(context.locale);
        let request = text_required(&arguments, "flow_id", text)?;
        let case = self
            .store
            .cases()
            .by_conversation(context.org, context.conversation)
            .map_err(|error| failure_of_read(error, text.flow_read_case, text))?
            .ok_or_else(|| text.flow_case_missing.to_owned())?;
        if case.status == RecordStatus::Closed {
            return Err(text.flow_service_closed.to_owned());
        }
        let slug = self.slug_request(context.org, case.agent_id, &request, text)?;
        match flow::start(
            &self.adjustments,
            &self.store,
            context.org,
            &case,
            &slug,
            Initiator::Agent,
            None,
        )
        .map_err(|error| failure_of_read(error, text.flow_read_opening, text))?
        {
            flow::Beginning::Open { execution, effects } => {
                let Some(load) =
                    flow::load_for_act(&self.adjustments, &self.store, context.org, &execution)
                else {
                    return Ok(fill(text.flow_started_no_step, &[&slug]));
                };
                let mut response = format!(
                    "{}\n{}",
                    fill(text.flow_started, &[&load.ir.flow.name]),
                    describe(&load.ir, &load.state, text, context.locale)
                );
                if effects > 0 {
                    response.push_str(&note_of_effect(text));
                }
                Ok(response)
            }
            flow::Beginning::AlreadyActive => Err(text.flow_already_active.to_owned()),
            flow::Beginning::Rejected(reason) => Err(format!("error: {reason}")),
        }
    }

    fn slug_request(
        &self,
        org: poph_types::OrgId,
        agent: poph_types::AgentId,
        request: &str,
        text: &ToolsText,
    ) -> Result<String, String> {
        let request = request.trim();
        let released = self
            .store
            .flows()
            .list_from_agent(org, agent)
            .map_err(|error| failure_of_read(error, text.flow_read_released, text))?;
        if let Some(flow) = released.iter().find(|flow| flow.slug == request) {
            return Ok(flow.slug.clone());
        }
        let lowercase = request.to_lowercase();
        let finding = released.iter().find(|flow| {
            flow.slug.to_lowercase() == lowercase || flow.name.to_lowercase() == lowercase
        });
        match finding {
            Some(flow) => Ok(flow.slug.clone()),
            None => Err(fill(text.flow_not_released, &[request])),
        }
    }
}

fn note_of_effect(text: &ToolsText) -> String {
    let note = if text.flow_effect_note == flow::NOTE_OF_EFFECT {
        flow::NOTE_OF_EFFECT
    } else {
        text.flow_effect_note
    };
    format!("\n{note}")
}

fn response_of_action(
    ir: &Ir,
    previous: &StateEngine,
    result: &engine::TransitionOutcome,
    repeated: bool,
    text: &ToolsText,
    locale: PromptLocale,
) -> String {
    let mut output = String::new();
    if repeated {
        output.push_str(text.flow_already_recorded);
        output.push('\n');
    }
    let new = &result.new_state;
    let advanced = new.current_node.id() != previous.current_node.id();
    match &new.current_node {
        Destination::Step { .. } if advanced => {
            output.push_str(&fill(text.flow_moved_forward, &[&ir.flow.name]));
        }
        Destination::Step { .. } => {
            output.push_str(&fill(text.flow_same_step, &[&ir.flow.name]));
        }
        Destination::End { .. } | Destination::Decision { .. } => {
            output.push_str(&fill(text.flow_reached_outcome, &[&ir.flow.name]));
        }
        Destination::Component { id } => {
            output.push_str(&fill(
                FlowsText::of(locale).component_at,
                &[&document_label(ir, id)],
            ));
        }
    }
    output.push_str(&describe(ir, new, text, locale));
    let mut other_effects = false;
    for produced in &result.effects {
        match &produced.effect {
            Effect::SendDocument { component, .. } => {
                output.push('\n');
                output.push_str(&fill(
                    FlowsText::of(locale).document_result_note,
                    &[&document_label(ir, component)],
                ));
            }
            _ => other_effects = true,
        }
    }
    if other_effects {
        output.push_str(&note_of_effect(text));
    }
    output
}

fn describe(ir: &Ir, state: &StateEngine, text: &ToolsText, locale: PromptLocale) -> String {
    let mut output = String::new();
    match &state.current_node {
        Destination::Step { id } => {
            let Some(step) = ir.steps.iter().find(|step| &step.id == id) else {
                return fill(text.flow_step_missing, &[&ir.flow.name]);
            };
            output.push_str(&fill(text.flow_current_step, &[&step.name]));
            if let Some(instruction) = step
                .instruction
                .as_deref()
                .map(str::trim)
                .filter(|instruction| !instruction.is_empty())
            {
                output.push_str(&fill(text.flow_step_guidance, &[instruction]));
            }
            let missing = engine::missing_fields(step, &state.data);
            output.push_str(&fill(text.flow_required_fields, &[&list(&missing, text)]));
            let mut waiting = engine::required_actors(step);
            waiting.retain(|actor| !state.actors_who_acted.contains(actor));
            if !waiting.is_empty() {
                output.push_str(&fill(text.flow_still_to_act, &[&list_of_actors(&waiting)]));
            }
            output.push_str(&fill(
                text.flow_valid_actions,
                &[&list_of_actions(step, text)],
            ));
        }
        Destination::Decision { .. } => {
            output.push_str(text.flow_decision);
        }
        Destination::Component { id } => {
            output.push_str(&fill(
                FlowsText::of(locale).component_at,
                &[&document_label(ir, id)],
            ));
        }
        Destination::End { result, .. } => {
            match result {
                Some(outcome) => output.push_str(&fill(text.flow_end_with_result, &[outcome])),
                None => output.push_str(text.flow_end),
            }
            if state.status != poph_types::ExecutionStatus::Active {
                output.push_str(text.flow_no_more_action);
            }
        }
    }
    output
}

fn list(items: &[String], text: &ToolsText) -> String {
    if items.is_empty() {
        return text.flow_none.to_owned();
    }
    items
        .iter()
        .map(|item| format!("`{item}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn list_of_actors(actors: &[ActionActor]) -> String {
    actors
        .iter()
        .map(|actor| actor.as_text().to_owned())
        .collect::<Vec<_>>()
        .join(", ")
}

fn list_of_actions(step: &poph_flows::ir::Step, text: &ToolsText) -> String {
    if step.actions.is_empty() {
        return text.flow_actions_none.to_owned();
    }
    step.actions
        .iter()
        .map(|action| format!("`{}` (\"{}\")", action.id, action.label))
        .collect::<Vec<_>>()
        .join(", ")
}

fn text_required(arguments: &Value, field: &str, text: &ToolsText) -> Result<String, String> {
    arguments
        .get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| fill(text.flow_argument_required, &[field]))
}

fn fields_argument(arguments: &Value, text: &ToolsText) -> Result<Map<String, Value>, String> {
    match arguments.get("fields") {
        None | Some(Value::Null) => Ok(Map::new()),
        Some(Value::Object(map)) => Ok(map.clone()),
        Some(_) => Err(text.flow_fields_object.to_owned()),
    }
}

fn key_optional(arguments: &Value, text: &ToolsText) -> Result<Option<String>, String> {
    match arguments.get("idempotency_key") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) if value.trim().is_empty() => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.trim().to_owned())),
        Some(_) => Err(text.flow_key_not_text.to_owned()),
    }
}

fn key_derived(execution: &Execution, current_node: &str, action: &str, fields: &Value) -> String {
    let mut hasher = DefaultHasher::new();
    fields.to_string().hash(&mut hasher);
    format!(
        "agente:{}:{current_node}:{action}:{:016x}",
        execution.id,
        hasher.finish()
    )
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

fn failure_of_read(error: StoreError, what: &str, text: &ToolsText) -> String {
    tracing::error!(error = %error, what, "flow tool failed in storage");
    fill(text.flow_read_failure, &[what])
}

fn error_of_transition(error: StoreError, action: &str, text: &ToolsText) -> String {
    match error {
        StoreError::Domain(poph_types::DomainError::VersionConflict { .. }) => {
            fill(text.flow_conflict, &[action])
        }
        StoreError::Domain(domain) => format!("error: {domain}"),
        other => failure_of_read(other, text.flow_read_write, text),
    }
}

fn could_not_read_the_flow(text: &ToolsText) -> String {
    text.flow_could_not_read.to_owned()
}

#[cfg(test)]
mod tests {
    use poph_flows::engine::{self, Context, start as engine_start};
    use poph_flows::{Limits, compile};
    use poph_store::StoreError;
    use poph_types::{DomainError, ExecutionId, PromptLocale};
    use serde_json::json;

    use super::{
        describe, error_of_transition, fill, key_derived, note_of_effect, response_of_action,
    };
    use crate::locales::ToolsText;

    const SCRIPT: &str = r#"flow(
    id = "localized_flow",
    name = "Schedule visit",
    start = "collect",
)

step(
    id = "collect",
    name = "Collection",
    instruction = "Ask for the client name.",
    fields = [field("name", "Name", required = True)],
    actions = [
        action("seguir", "Follow", requires = ["name"], goes_to = end("pronto")),
    ],
)
"#;

    const SCRIPT_WITH_DOCUMENT: &str = r#"flow(
    id = "localized_flow",
    name = "Schedule visit",
    start = "collect",
)

step(
    id = "collect",
    name = "Collection",
    instruction = "Ask for the client name.",
    fields = [field("name", "Name", required = True)],
    actions = [
        action("next", "Next", requires = ["name"], goes_to = "send_proposal"),
    ],
)

step(
    id = "confirm",
    name = "Confirm",
    actions = [
        action("done", "Done", goes_to = end("done", result = "Proposal sent")),
    ],
)

send_document(
    id = "send_proposal",
    name = "Send proposal",
    document = "file_proposal",
    values = [document_value("name", source = "collect.name")],
    goes_to = "confirm",
)
"#;

    fn rule_evaluator() -> poph_flows::rules::RuleEvaluator {
        poph_flows::rules::RuleEvaluator::without_functions()
    }

    fn fields_of(
        items: &[(&str, serde_json::Value)],
    ) -> serde_json::Map<String, serde_json::Value> {
        items
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect()
    }

    fn execution() -> poph_store::Execution {
        poph_store::Execution {
            id: ExecutionId::generate(),
            org_id: poph_types::OrgId::generate(),
            case_id: poph_types::RecordId::generate(),
            flow_id: poph_types::FlowId::generate(),
            revision_id: poph_types::RevisionId::generate(),
            status: poph_types::ExecutionStatus::Active,
            current_node: "collect".to_owned(),
            data_json: "{}".to_owned(),
            result: None,
            end_reason: None,
            started_at: 0,
            finished_at: None,
            version: 1,
        }
    }

    #[test]
    fn key_derived_stable_changes_with_a_call() {
        let execution = execution();
        let fields = serde_json::json!({ "nome": "Ana Teste" });
        let first = key_derived(&execution, "collect", "seguir", &fields);
        assert_eq!(
            first,
            key_derived(&execution, "collect", "seguir", &fields),
            "the same call has the same key"
        );
        assert_ne!(
            first,
            key_derived(
                &execution,
                "collect",
                "seguir",
                &serde_json::json!({"nome": "Bia"})
            ),
            "another field value is another call"
        );
        assert_ne!(
            first,
            key_derived(&execution, "confirmation", "seguir", &fields),
            "the same action in another step is another call"
        );
        assert!(first.starts_with("agente:"), "{first}");
    }

    #[test]
    fn conflict_of_version_becomes_notice_of_corrida() {
        let error = StoreError::Domain(DomainError::VersionConflict {
            entity: "flow execution",
            id: "fake-execution".to_owned(),
            expected: 1,
            current: 2,
        });
        let text = error_of_transition(error, "seguir", ToolsText::of(PromptLocale::En));
        assert!(text.contains("someone else acted"), "{text}");
        assert!(text.contains("`seguir`"), "{text}");
    }

    #[test]
    fn describe_speaks_the_locale_and_keeps_identifiers() {
        let compiled = compile(SCRIPT, &Limits::default());
        let ir = compiled.ir().expect("the test flow compiles");
        let state = engine_start(ir).expect("the flow starts");
        let english = describe(
            ir,
            &state,
            ToolsText::of(PromptLocale::En),
            PromptLocale::En,
        );
        assert!(
            english.contains("Current step: \"Collection\"."),
            "{english}"
        );
        assert!(
            english.contains("Required fields missing: `name`."),
            "{english}"
        );
        assert!(english.contains("Valid actions: `seguir`"), "{english}");
        for locale in [PromptLocale::PtBr, PromptLocale::Es] {
            let text = ToolsText::of(locale);
            let localized = describe(ir, &state, text, locale);
            assert!(
                localized.contains(&fill(text.flow_current_step, &["Collection"])),
                "{localized}"
            );
            assert!(
                localized.contains(&fill(text.flow_required_fields, &["`name`"])),
                "{localized}"
            );
            assert!(
                localized.contains(&fill(text.flow_valid_actions, &["`seguir` (\"Follow\")"])),
                "{localized}"
            );
            assert_ne!(localized, english, "the description follows the locale");
        }
    }

    #[test]
    fn response_of_action_reports_the_same_step_in_every_locale() {
        let compiled = compile(SCRIPT, &Limits::default());
        let ir = compiled.ir().expect("the test flow compiles");
        let state = engine_start(ir).expect("the flow starts");
        let outcome = engine::TransitionOutcome {
            new_state: state.clone(),
            events: Vec::new(),
            effects: Vec::new(),
            waiting: Vec::new(),
            repeated: false,
            ends_service: false,
            rule_error: false,
        };
        let english = response_of_action(
            ir,
            &state,
            &outcome,
            false,
            ToolsText::of(PromptLocale::En),
            PromptLocale::En,
        );
        assert!(english.contains("stays in the same step"), "{english}");
        for locale in [PromptLocale::PtBr, PromptLocale::Es] {
            let text = ToolsText::of(locale);
            let localized = response_of_action(ir, &state, &outcome, false, text, locale);
            assert!(
                localized.contains(&fill(text.flow_same_step, &[&ir.flow.name])),
                "{localized}"
            );
            let repeated = response_of_action(ir, &state, &outcome, true, text, locale);
            assert!(
                repeated.starts_with(text.flow_already_recorded),
                "{repeated}"
            );
        }
    }

    #[test]
    fn flow_without_component_keeps_the_result_note_unchanged() {
        let compiled = compile(SCRIPT, &Limits::default());
        let ir = compiled.ir().expect("the test flow compiles");
        let state = engine_start(ir).expect("the flow starts");
        let evaluator = rule_evaluator();
        let context = Context::new(&evaluator);
        let outcome = engine::execute_action(
            ir,
            &state,
            "seguir",
            &fields_of(&[("name", json!("Ana"))]),
            poph_types::ActionActor::Agent,
            None,
            &context,
        )
        .expect("the action reaches the end");
        let text = response_of_action(
            ir,
            &state,
            &outcome,
            false,
            ToolsText::of(PromptLocale::En),
            PromptLocale::En,
        );
        assert_eq!(
            text,
            "Action recorded: the flow \"Schedule visit\" reached the outcome.\nThe execution reached the end. There is no more action to execute in this flow."
        );
    }

    #[test]
    fn response_of_action_notes_the_document_without_customer_values() {
        let compiled = compile(SCRIPT_WITH_DOCUMENT, &Limits::default());
        let ir = compiled.ir().expect("the test flow compiles");
        let state = engine_start(ir).expect("the flow starts");
        let evaluator = rule_evaluator();
        let context = Context::new(&evaluator);
        let outcome = engine::execute_action(
            ir,
            &state,
            "next",
            &fields_of(&[("name", json!("Ana Ficticia"))]),
            poph_types::ActionActor::Agent,
            None,
            &context,
        )
        .expect("the action crosses the component");
        assert_eq!(outcome.effects.len(), 1);
        assert!(matches!(
            outcome.effects[0].effect,
            poph_flows::ir::Effect::SendDocument { .. }
        ));
        let english = response_of_action(
            ir,
            &state,
            &outcome,
            false,
            ToolsText::of(PromptLocale::En),
            PromptLocale::En,
        );
        assert!(
            english.contains(
                "The system will send the document \"Send proposal\" (send_proposal) after your reply; do not promise another delivery."
            ),
            "{english}"
        );
        assert!(english.contains("Current step: \"Confirm\"."), "{english}");
        assert!(!english.contains("Ana Ficticia"), "{english}");
        assert!(!english.contains("scheduled a message"), "{english}");
        for locale in [PromptLocale::PtBr, PromptLocale::Es] {
            let text = ToolsText::of(locale);
            let localized = response_of_action(ir, &state, &outcome, false, text, locale);
            let flows = poph_flows::locales::FlowsText::of(locale);
            let expected = fill(
                flows.document_result_note,
                &["\"Send proposal\" (send_proposal)"],
            );
            assert!(localized.contains(&expected), "{localized}");
            assert!(!localized.contains("Ana Ficticia"), "{localized}");
            assert_ne!(localized, english);
        }
    }

    #[test]
    fn message_effects_keep_the_generic_note() {
        let compiled = compile(SCRIPT, &Limits::default());
        let ir = compiled.ir().expect("the test flow compiles");
        let mut state = engine_start(ir).expect("the flow starts");
        let previous = state.clone();
        state.current_node = poph_flows::ir::Destination::Step {
            id: "confirmation".to_owned(),
        };
        let outcome = engine::TransitionOutcome {
            new_state: state,
            events: Vec::new(),
            effects: vec![poph_flows::ProducedEffect {
                key: "step:collect/0".to_owned(),
                no: "step:collect".to_owned(),
                index: 0,
                effect: poph_flows::ir::Effect::MessageToCustomer {
                    text: "I will confirm your visit shortly.".to_owned(),
                },
            }],
            waiting: Vec::new(),
            repeated: false,
            ends_service: false,
            rule_error: false,
        };
        let text = response_of_action(
            ir,
            &previous,
            &outcome,
            false,
            ToolsText::of(PromptLocale::En),
            PromptLocale::En,
        );
        assert!(
            text.ends_with(&note_of_effect(ToolsText::of(PromptLocale::En))),
            "{text}"
        );
        assert!(
            !text.contains("The system will send the document"),
            "{text}"
        );
    }

    #[test]
    fn note_of_effect_follows_the_locale() {
        let english = note_of_effect(ToolsText::of(PromptLocale::En));
        assert_eq!(
            english,
            "\nThe flow scheduled a message of its own, which goes out after your reply: do not \
             repeat it."
        );
        for locale in [PromptLocale::PtBr, PromptLocale::Es] {
            let text = ToolsText::of(locale);
            assert_eq!(note_of_effect(text), format!("\n{}", text.flow_effect_note));
            assert_ne!(note_of_effect(text), english);
        }
    }
}
