use std::sync::Arc;

use poph_core::llm::Tool;
use poph_store::{Agent, ConversationStatus, Store, StoreError};
use poph_types::{DepartmentId, DomainError};
use serde_json::Value;

use super::tools::{DefaultRegistry, InternalTool, ToolContext, ToolFuture};
use crate::config_hot::HotAgent;
use crate::locales::ToolsText;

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

pub(super) fn amend_offered(offered: &mut Vec<Tool>, hot_agent: &HotAgent, channel: &str) {
    let agent = &hot_agent.agent;
    if channel == "site" || !agent.handoff_active || destination_of(agent).is_none() {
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
    let template = ToolsText::of(hot_agent.locale).transfer_situations;
    for tool in offered.iter_mut().filter(|tool| tool.name == NAME_TOOL) {
        tool.description
            .push_str(&fill(template, &[&situations.join("; ")]));
    }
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
            "could not read the agent configuration; the conversation was not transferred"
                .to_owned()
        })?;
    if !agent.handoff_active {
        return Err(
            "human handoff is not enabled for this agent; do not promise a transfer".to_owned(),
        );
    }
    let Some(destination) = destination_of(&agent) else {
        return Err(
            "no handoff destination is configured for this agent; do not promise a transfer"
                .to_owned(),
        );
    };
    let conversation = store
        .conversations()
        .get(context.org, context.conversation)
        .map_err(|_| "could not read the conversation; nothing was transferred".to_owned())?;
    match conversation.status {
        ConversationStatus::Closed => {
            return Err(
                "this conversation is closed; it cannot be transferred and nothing changed"
                    .to_owned(),
            );
        }
        ConversationStatus::Transferred => {
            return Ok(
                "This conversation was already transferred; nothing changed. Confirm to the \
                 customer that a person from the team continues the service. Do not promise a \
                 time or deadline for the answer."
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
            "this conversation is closed; it cannot be transferred and nothing changed".to_owned(),
        ),
        Err(_) => Err("could not transfer the conversation; nothing changed".to_owned()),
    }
}

fn reason_of(arguments: &Value) -> Result<String, String> {
    let Some(value) = arguments.get("reason") else {
        return Ok(String::new());
    };
    if value.is_null() {
        return Ok(String::new());
    }
    let Some(text) = value.as_str() else {
        return Err("the `reason` argument must be a string".to_owned());
    };
    Ok(text.chars().take(MAX_REASON_CHARS).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use poph_store::Status;
    use poph_types::{AgentId, OrgId, PromptLocale};

    fn hot_agent() -> HotAgent {
        HotAgent {
            agent: Agent {
                id: AgentId::generate(),
                org_id: OrgId::generate(),
                name: String::new(),
                slug: String::new(),
                description: String::new(),
                status: Status::Active,
                kind: String::new(),
                agent_type: String::new(),
                category: String::new(),
                default_department: None,
                handoff_active: true,
                handoff_department: Some(DepartmentId::generate()),
                provider: String::new(),
                model: String::new(),
                temperature: None,
                max_output_tokens: None,
                max_context_messages: 0,
                max_context_tokens: 0,
                max_tool_rounds: 0,
                max_tools_per_message: 0,
                rag_top_k: 0,
                rag_cutoff: 0.0,
                jev_json: "{}".to_owned(),
                version: 0,
                created_at: 0,
                updated_at: 0,
            },
            instructions: None,
            structured: None,
            markdown: String::new(),
            locale: PromptLocale::En,
            tools: vec![NAME_TOOL.to_owned()],
            top_k: 0,
            cutoff: 0.0,
            version_instructions: 0,
            bytes: 0,
        }
    }

    fn offered_transferir() -> Vec<Tool> {
        vec![Tool {
            name: NAME_TOOL.to_owned(),
            description: DESCRIPTION.to_owned(),
            parameters: serde_json::json!({"type": "object"}),
        }]
    }

    #[test]
    fn site_channel_removes_transferir_from_offered() {
        let mut offered = offered_transferir();
        amend_offered(&mut offered, &hot_agent(), "site");
        assert!(
            offered.iter().all(|tool| tool.name != NAME_TOOL),
            "transferir must not be offered on the site channel: {offered:?}"
        );
    }

    #[test]
    fn non_site_channels_keep_transferir_when_handoff_is_configured() {
        for channel in ["whatsapp", "cli", "test", "web"] {
            let mut offered = offered_transferir();
            amend_offered(&mut offered, &hot_agent(), channel);
            assert!(
                offered.iter().any(|tool| tool.name == NAME_TOOL),
                "transferir stays offered on the {channel} channel: {offered:?}"
            );
        }
    }
}
