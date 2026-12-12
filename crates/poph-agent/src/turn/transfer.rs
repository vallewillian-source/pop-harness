use std::sync::Arc;

use poph_core::llm::Tool;
use poph_store::{Agent, ConversationStatus, Store, StoreError};
use poph_types::{DepartmentId, DomainError};
use serde_json::Value;

use super::tools::{DefaultRegistry, InternalTool, ToolContext, ToolFuture};
use crate::config_hot::HotAgent;

pub const NAME_TOOL: &str = "transferir";

pub const MAX_REASON_CHARS: usize = 300;

const DESCRIPTION: &str = "Hands the conversation to the human team and ends the agent's handling \
    of it. Call it when the customer asks for a person, or when the case is outside what the \
    agent may answer, including when a principle's fallback is transfer. Do not promise a \
    transfer in text; call this tool instead.";

pub fn register(registration: DefaultRegistry, store: Arc<Store>) -> DefaultRegistry {
    registration.with(Arc::new(TransferTool(store)) as Arc<dyn InternalTool>)
}

pub fn destination_of(agent: &Agent) -> Option<DepartmentId> {
    agent.handoff_department.or(agent.default_department)
}

pub(super) fn amend_offered(offered: &mut Vec<Tool>, hot_agent: &HotAgent) {
    let agent = &hot_agent.agent;
    if !agent.handoff_active || destination_of(agent).is_none() {
        offered.retain(|tool| tool.name != NAME_TOOL);
        return;
    }
    let situations: Vec<String> = poph_jev::handoff_situations_from_agent(&agent.jev_json)
        .into_iter()
        .map(|situation| situation.trim().to_owned())
        .filter(|situation| !situation.is_empty())
        .collect();
    if situations.is_empty() {
        return;
    }
    for tool in offered.iter_mut().filter(|tool| tool.name == NAME_TOOL) {
        tool.description.push_str(&format!(
            " Transfer when any of these situations applies: {}.",
            situations.join("; ")
        ));
    }
}

struct TransferTool(Arc<Store>);

impl InternalTool for TransferTool {
    fn name(&self) -> &'static str {
        NAME_TOOL
    }

    fn description(&self) -> &'static str {
        DESCRIPTION
    }

    fn parameters(&self) -> Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "reason": {
                    "type": "string",
                    "description": "Optional short reason for the handoff, in a few words."
                }
            },
            "required": [],
            "additionalProperties": false
        })
    }

    fn run(&self, context: ToolContext, arguments: Value) -> ToolFuture {
        let store = Arc::clone(&self.0);
        Box::pin(async move { run_transfer(&store, &context, &arguments) })
    }
}

fn run_transfer(store: &Store, context: &ToolContext, arguments: &Value) -> Result<String, String> {
    let reason = reason_of(arguments)?;
    let agent = store
        .agents()
        .get(context.org, context.agent)
        .map_err(|_| {
            "error: could not read the agent configuration; the conversation was not transferred"
                .to_owned()
        })?;
    if !agent.handoff_active {
        return Err(
            "error: human handoff is not enabled for this agent; do not promise a transfer"
                .to_owned(),
        );
    }
    let Some(destination) = destination_of(&agent) else {
        return Err(
            "error: no handoff destination is configured for this agent; do not promise a transfer"
                .to_owned(),
        );
    };
    let conversation = store
        .conversations()
        .get(context.org, context.conversation)
        .map_err(|_| {
            "error: could not read the conversation; nothing was transferred".to_owned()
        })?;
    match conversation.status {
        ConversationStatus::Closed => {
            return Err(
                "error: this conversation is closed; it cannot be transferred and nothing changed"
                    .to_owned(),
            );
        }
        ConversationStatus::Transferred => {
            return Ok(
                "This conversation was already transferred; nothing changed. Confirm to the \
                 customer that a person from the team continues the service."
                    .to_owned(),
            );
        }
        ConversationStatus::Open => {}
    }
    let detail = serde_json::json!({
        "origin": "tool",
        "tool": NAME_TOOL,
        "reason": reason,
    })
    .to_string();
    match store.conversations().transfer_audited(
        context.org,
        context.conversation,
        Some(destination),
        Some("turn".to_owned()),
        detail,
    ) {
        Ok(_) => Ok(
            "Conversation transferred to the human team. Confirm to the customer, in your \
             reply, that a person from the team continues the service. Do not promise a time \
             or deadline for the answer."
                .to_owned(),
        ),
        Err(StoreError::Domain(DomainError::ConversationClosed { .. })) => Err(
            "error: this conversation is closed; it cannot be transferred and nothing changed"
                .to_owned(),
        ),
        Err(_) => Err("error: could not transfer the conversation; nothing changed".to_owned()),
    }
}

fn reason_of(arguments: &Value) -> Result<String, String> {
    let Some(value) = arguments.get("reason") else {
        return Ok(String::new());
    };
    let Some(text) = value.as_str() else {
        return Err("error: the `reason` argument must be a string".to_owned());
    };
    Ok(text.chars().take(MAX_REASON_CHARS).collect())
}
