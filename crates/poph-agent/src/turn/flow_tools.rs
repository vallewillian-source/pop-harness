use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use poph_flows::engine::{self, Context as ContextEngine, State as StateEngine, execute_action};
use poph_flows::ir::{Destination, Ir};
use poph_store::{Case, Execution, Store, StoreError, TransitionExtras};
use poph_types::{ActionActor, FlowsConfig, RecordStatus};
use serde_json::{Map, Value};

use super::flow::{self, AdjustmentsFlow, Initiator};
use super::tools::{DefaultRegistry, InternalTool, ToolContext, ToolFuture};
use crate::flows_transition::transition_engine;

pub const NAME_RUN_ACTION: &str = "fluxo_executar_acao";
pub const NAME_ABANDON: &str = "fluxo_abandonar";
pub const NAME_START: &str = flow::NAME_TOOL_START;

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

impl InternalTool for CloseService {
    fn name(&self) -> &'static str {
        "atendimento_encerrar"
    }
    fn description(&self) -> &'static str {
        "Closes the service when it is complete. Write the farewell in your reply; this tool does not send a message."
    }
    fn parameters(&self) -> Value {
        serde_json::json!({"type":"object", "properties":{"reason":{"type":"string"}},
            "required":["reason"], "additionalProperties":false})
    }
    fn run(&self, context: ToolContext, arguments: Value) -> ToolFuture {
        let store = Arc::clone(&self.0);
        Box::pin(async move {
            let reason = text_required(&arguments, "reason")?;
            match store.conversations().close_by_agent(
                context.org,
                context.conversation,
                context.agent,
                reason,
            ) {
                Ok(true) => Ok("Service closed. Answer the customer with the farewell.".to_owned()),
                Ok(false) => Ok("Service already closed; nothing changed.".to_owned()),
                Err(_) => Err("Could not close the service.".to_owned()),
            }
        })
    }
}

struct RunAction(FlowTurn);

impl InternalTool for RunAction {
    fn name(&self) -> &'static str {
        NAME_RUN_ACTION
    }

    fn description(&self) -> &'static str {
        "Runs an action of the current step of the service flow in progress (the list of valid \
         actions is in the <fluxo_em_andamento> block of the prompt). Use it with the fields the step \
         collects when the customer has already given them. If the action does not exist in the step, \
         the answer brings the valid ones and nothing changes."
    }

    fn parameters(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "description": "Action id, exactly as it appears in `Actions in this step` in the flow block."
                },
                "fields": {
                    "type": "object",
                    "description": "Fields of the step that the customer gave in this message, in the format {\"campo\": \"value\"}."
                },
                "chave_idempotencia": {
                    "type": "string",
                    "description": "Optional. Repeating the same key returns the same outcome without storing it again. Without it, the key is derived from the action itself."
                }
            },
            "required": ["action"],
            "additionalProperties": false
        })
    }

    fn run(&self, context: ToolContext, arguments: Value) -> ToolFuture {
        let common = self.0.clone();
        Box::pin(async move { common.run_action(context, arguments) })
    }
}

impl FlowTurn {
    fn run_action(&self, context: ToolContext, arguments: Value) -> Result<String, String> {
        let action = text_required(&arguments, "action")?;
        let fields = fields_argument(&arguments)?;
        let informed = key_optional(&arguments)?;
        let (case, execution) = self.case_execution(&context)?;
        let key = informed.unwrap_or_else(|| {
            key_derived(
                &execution,
                &execution.current_node,
                &action,
                &Value::Object(fields.clone()),
            )
        });
        if let Some(state) = self.repetition_already_applied(&context, &execution, &key)? {
            return Ok(format!(
                "This action was already recorded; nothing changed.\n{}",
                state
            ));
        }
        let load = match flow::load_for_act(&self.adjustments, &self.store, context.org, &execution)
        {
            Some(load) => load,
            None => return Err(could_not_read_the_flow()),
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
        .map_err(|error| format!("error: {error}\n{}", describe(&load.ir, &load.state)))?;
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
            .map_err(|error| error_of_transition(error, &action))?;
        Ok(response_of_action(
            &load.ir,
            &load.state,
            &result,
            stored.repeated,
        ))
    }

    fn repetition_already_applied(
        &self,
        context: &ToolContext,
        execution: &Execution,
        key: &str,
    ) -> Result<Option<String>, String> {
        let applied = self
            .store
            .executions()
            .transition_already_applied(context.org, execution.id, key)
            .map_err(|error| failure_of_read(error, "the action key"))?;
        if !applied {
            return Ok(None);
        }
        let Some(load) = flow::load_for_act(&self.adjustments, &self.store, context.org, execution)
        else {
            return Ok(Some(String::new()));
        };
        Ok(Some(describe(&load.ir, &load.state)))
    }

    fn case_execution(&self, context: &ToolContext) -> Result<(Case, Execution), String> {
        let case = self
            .store
            .cases()
            .by_conversation(context.org, context.conversation)
            .map_err(|error| failure_of_read(error, "the service Case"))?
            .ok_or_else(|| {
                "error: this service does not have a Case yet; there is no flow to act on"
                    .to_owned()
            })?;
        if case.status == RecordStatus::Closed {
            return Err(
                "error: the service is already closed; the customer's next message opens another one"
                    .to_owned(),
            );
        }
        let execution = self
            .store
            .executions()
            .active_of_case(context.org, case.id)
            .map_err(|error| failure_of_read(error, "the flow execution"))?
            .ok_or_else(|| {
                "error: there is no flow in progress in this service; follow the conversation normally"
                    .to_owned()
            })?;
        Ok((case, execution))
    }
}

struct Abandon(FlowTurn);

impl InternalTool for Abandon {
    fn name(&self) -> &'static str {
        NAME_ABANDON
    }

    fn description(&self) -> &'static str {
        "Abandons the service flow in progress, with a short reason that stays in the history. \
         Use it when the customer gives up or changes the subject and the script no longer fits. It \
         sends nothing to the customer: the farewell is the text of your reply."
    }

    fn parameters(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "reason": {
                    "type": "string",
                    "description": "Why the flow is being abandoned, in a few words."
                },
                "chave_idempotencia": {
                    "type": "string",
                    "description": "Optional. Repeating the same key does not repeat the abandonment event."
                }
            },
            "required": ["reason"],
            "additionalProperties": false
        })
    }

    fn run(&self, context: ToolContext, arguments: Value) -> ToolFuture {
        let common = self.0.clone();
        Box::pin(async move { common.run_abandono(context, arguments) })
    }
}

impl FlowTurn {
    fn run_abandono(&self, context: ToolContext, arguments: Value) -> Result<String, String> {
        let reason = text_required(&arguments, "reason")?;
        let informed = key_optional(&arguments)?;
        let (_case, execution) = self.case_execution(&context)?;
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
            .map_err(|error| failure_of_read(error, "the abandonment key"))?
        {
            return Ok("This flow was already abandoned; nothing changed.".to_owned());
        }
        let load = match flow::load_for_act(&self.adjustments, &self.store, context.org, &execution)
        {
            Some(load) => load,
            None => return Err(could_not_read_the_flow()),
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
            .map_err(|error| error_of_transition(error, "abandonar"))?;
        Ok(format!(
            "Flow \"{}\" abandoned. The Case stays open; follow the conversation without the script.",
            load.ir.flow.name
        ))
    }
}

struct Start(FlowTurn);

impl InternalTool for Start {
    fn name(&self) -> &'static str {
        NAME_START
    }

    fn description(&self) -> &'static str {
        "Starts a service flow released to you, by the id that appears in the \
         <fluxos_de_atendimento> list. Use it only when the customer message clearly asks for one of \
         the flows; after starting it, follow the step that the answer indicates."
    }

    fn parameters(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "fluxo_id": {
                    "type": "string",
                    "description": "Flow id, exactly as it appears in <fluxos_de_atendimento>."
                }
            },
            "required": ["fluxo_id"],
            "additionalProperties": false
        })
    }

    fn run(&self, context: ToolContext, arguments: Value) -> ToolFuture {
        let common = self.0.clone();
        Box::pin(async move { common.run_beginning(context, arguments) })
    }
}

impl FlowTurn {
    fn run_beginning(&self, context: ToolContext, arguments: Value) -> Result<String, String> {
        let request = text_required(&arguments, "fluxo_id")?;
        let case = self
            .store
            .cases()
            .by_conversation(context.org, context.conversation)
            .map_err(|error| failure_of_read(error, "the service Case"))?
            .ok_or_else(|| {
                "error: this service does not have a Case yet; there is no flow to start".to_owned()
            })?;
        if case.status == RecordStatus::Closed {
            return Err(
                "error: the service is already closed; the customer's next message opens another one"
                    .to_owned(),
            );
        }
        let slug = self.slug_request(context.org, case.agent_id, &request)?;
        match flow::start(
            &self.adjustments,
            &self.store,
            context.org,
            &case,
            &slug,
            Initiator::Agent,
            None,
        )
        .map_err(|error| failure_of_read(error, "the flow opening"))?
        {
            flow::Beginning::Open { execution, effects } => {
                let Some(load) =
                    flow::load_for_act(&self.adjustments, &self.store, context.org, &execution)
                else {
                    return Ok(format!(
                        "Flow `{slug}` started. The step block enters on the next turn."
                    ));
                };
                let mut response = format!(
                    "Flow \"{}\" started.\n{}",
                    load.ir.flow.name,
                    describe(&load.ir, &load.state)
                );
                if effects > 0 {
                    response.push_str(&note_of_effect());
                }
                Ok(response)
            }
            flow::Beginning::AlreadyActive => Err(
                "error: there is already a flow in progress in this service; continue in it"
                    .to_owned(),
            ),
            flow::Beginning::Rejected(reason) => Err(format!("error: {reason}")),
        }
    }

    fn slug_request(
        &self,
        org: poph_types::OrgId,
        agent: poph_types::AgentId,
        request: &str,
    ) -> Result<String, String> {
        let request = request.trim();
        let released = self
            .store
            .flows()
            .list_from_agent(org, agent)
            .map_err(|error| failure_of_read(error, "the released flows"))?;
        if let Some(flow) = released.iter().find(|flow| flow.slug == request) {
            return Ok(flow.slug.clone());
        }
        let lowercase = request.to_lowercase();
        let finding = released.iter().find(|flow| {
            flow.slug.to_lowercase() == lowercase || flow.name.to_lowercase() == lowercase
        });
        match finding {
            Some(flow) => Ok(flow.slug.clone()),
            None => Err(format!(
                "error: the flow `{request}` is not among the ones released for this service; \
                 use an id from <fluxos_de_atendimento>"
            )),
        }
    }
}

fn note_of_effect() -> String {
    format!("\n{}", flow::NOTE_OF_EFFECT)
}

fn response_of_action(
    ir: &Ir,
    previous: &StateEngine,
    result: &engine::TransitionOutcome,
    repeated: bool,
) -> String {
    let mut output = String::new();
    if repeated {
        output.push_str("This action was already recorded; nothing changed.\n");
    }
    let new = &result.new_state;
    let advanced = new.current_node.id() != previous.current_node.id();
    match &new.current_node {
        Destination::Step { .. } if advanced => {
            output.push_str(&format!(
                "Action recorded: the flow \"{}\" moved forward.\n",
                ir.flow.name
            ));
        }
        Destination::Step { .. } => {
            output.push_str(&format!(
                "Action recorded: the flow \"{}\" stays in the same step.\n",
                ir.flow.name
            ));
        }
        Destination::End { .. } | Destination::Decision { .. } => {
            output.push_str(&format!(
                "Action recorded: the flow \"{}\" reached the outcome.\n",
                ir.flow.name
            ));
        }
    }
    output.push_str(&describe(ir, new));
    if !result.effects.is_empty() {
        output.push_str(&note_of_effect());
    }
    output
}

fn describe(ir: &Ir, state: &StateEngine) -> String {
    let mut output = String::new();
    match &state.current_node {
        Destination::Step { id } => {
            let Some(step) = ir.steps.iter().find(|step| &step.id == id) else {
                return format!(
                    "Flow \"{}\": the current step does not exist in the published revision.",
                    ir.flow.name
                );
            };
            output.push_str(&format!("Current step: \"{}\".", step.name));
            if let Some(instruction) = step
                .instruction
                .as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty())
            {
                output.push_str(&format!("\nStep guidance: {instruction}"));
            }
            let missing = engine::missing_fields(step, &state.data);
            output.push_str(&format!("\nRequired fields missing: {}.", list(&missing)));
            let mut waiting = engine::required_actors(step);
            waiting.retain(|actor| !state.actors_who_acted.contains(actor));
            if !waiting.is_empty() {
                output.push_str(&format!(
                    "\nStill to act in this step: {}.",
                    list_of_actors(&waiting)
                ));
            }
            output.push_str(&format!("\nValid actions: {}.", list_of_actions(step)));
        }
        Destination::Decision { .. } => {
            output.push_str(
                "The execution is at a flow decision: the system resolves it before any action.",
            );
        }
        Destination::End { result, .. } => {
            let outcome = match result {
                Some(text) => format!(" with the result \"{text}\""),
                None => String::new(),
            };
            output.push_str(&format!("The execution reached the end{outcome}."));
            if state.status != poph_types::ExecutionStatus::Active {
                output.push_str(" There is no more action to execute in this flow.");
            }
        }
    }
    output
}

fn list(items: &[String]) -> String {
    if items.is_empty() {
        return "none".to_owned();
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

fn list_of_actions(step: &poph_flows::ir::Step) -> String {
    if step.actions.is_empty() {
        return "none (the step has no exit)".to_owned();
    }
    step.actions
        .iter()
        .map(|action| format!("`{}` (\"{}\")", action.id, action.label))
        .collect::<Vec<_>>()
        .join(", ")
}

fn text_required(arguments: &Value, field: &str) -> Result<String, String> {
    arguments
        .get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| format!("error: the `{field}` argument is required and cannot be empty"))
}

fn fields_argument(arguments: &Value) -> Result<Map<String, Value>, String> {
    match arguments.get("fields") {
        None | Some(Value::Null) => Ok(Map::new()),
        Some(Value::Object(map)) => Ok(map.clone()),
        Some(_) => {
            Err("error: the `campos` argument must be an object {\"campo\": \"value\"}".to_owned())
        }
    }
}

fn key_optional(arguments: &Value) -> Result<Option<String>, String> {
    match arguments.get("chave_idempotencia") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.trim().is_empty() => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.trim().to_owned())),
        Some(_) => Err("error: the `chave_idempotencia` argument must be text".to_owned()),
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

fn failure_of_read(error: StoreError, what: &str) -> String {
    tracing::error!(error = %error, what, "flow tool failed in storage");
    format!(
        "error: could not read {what} now; follow the conversation without the flow in this message"
    )
}

fn error_of_transition(error: StoreError, action: &str) -> String {
    match error {
        StoreError::Domain(poph_types::DomainError::VersionConflict { .. }) => format!(
            "error: someone else acted on this flow at the same time and the step changed; the \
             action `{action}` was not recorded"
        ),
        StoreError::Domain(domain) => format!("error: {domain}"),
        other => failure_of_read(other, "the flow write"),
    }
}

fn could_not_read_the_flow() -> String {
    "error: could not read the current step of this flow; follow the conversation without it in \
     this message"
        .to_owned()
}

#[cfg(test)]
mod tests {
    use poph_types::{DomainError, ExecutionId};

    use poph_store::StoreError;

    use super::{error_of_transition, key_derived};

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
        let text = error_of_transition(error, "seguir");
        assert!(text.contains("someone else acted"), "{text}");
        assert!(text.contains("`seguir`"), "{text}");
    }
}
