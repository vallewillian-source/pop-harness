use std::sync::Arc;

use poph_core::llm::Tool;
use poph_store::{Agent, ConversationStatus, Store, StoreError};
use poph_types::{DepartmentId, DomainError, PromptLocale};
use serde_json::Value;

use super::tools::{DefaultRegistry, InternalTool, ToolContext, ToolFuture};
use crate::config_hot::HotAgent;
use crate::locales::ToolsText;

pub const NAME_TOOL: &str = "transferir";

pub const MAX_REASON_CHARS: usize = 300;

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

fn parameters_for(locale: PromptLocale) -> Value {
    let text = ToolsText::of(locale);
    serde_json::json!({
        "type": "object",
        "properties": {
            "reason": {
                "type": "string",
                "description": text.transfer_parameter_reason
            }
        },
        "required": [],
        "additionalProperties": false
    })
}

struct TransferTool(Arc<Store>);

impl InternalTool for TransferTool {
    fn name(&self) -> &'static str {
        NAME_TOOL
    }

    fn description(&self) -> &'static str {
        ToolsText::of(PromptLocale::En).transfer_description
    }

    fn parameters(&self) -> Value {
        parameters_for(PromptLocale::En)
    }

    fn definition(&self, locale: PromptLocale) -> Tool {
        Tool {
            name: NAME_TOOL.to_owned(),
            description: ToolsText::of(locale).transfer_description.to_owned(),
            parameters: parameters_for(locale),
        }
    }

    fn run(&self, context: ToolContext, arguments: Value) -> ToolFuture {
        let store = Arc::clone(&self.0);
        Box::pin(async move { run_transfer(&store, &context, &arguments) })
    }
}

fn run_transfer(store: &Store, context: &ToolContext, arguments: &Value) -> Result<String, String> {
    let text = ToolsText::of(context.locale);
    let reason = reason_of(arguments, text)?;
    let agent = store
        .agents()
        .get(context.org, context.agent)
        .map_err(|_| text.transfer_agent_read_error.to_owned())?;
    if !agent.handoff_active {
        return Err(text.transfer_disabled.to_owned());
    }
    let Some(destination) = destination_of(&agent) else {
        return Err(text.transfer_no_destination.to_owned());
    };
    let conversation = store
        .conversations()
        .get(context.org, context.conversation)
        .map_err(|_| text.transfer_conversation_read_error.to_owned())?;
    match conversation.status {
        ConversationStatus::Closed => {
            return Err(text.transfer_closed.to_owned());
        }
        ConversationStatus::Transferred => {
            return Ok(text.transfer_already.to_owned());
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
        Ok(_) => Ok(text.transfer_done.to_owned()),
        Err(StoreError::Domain(DomainError::ConversationClosed { .. })) => {
            Err(text.transfer_closed.to_owned())
        }
        Err(_) => Err(text.transfer_failure.to_owned()),
    }
}

fn reason_of(arguments: &Value, text: &ToolsText) -> Result<String, String> {
    let Some(value) = arguments.get("reason") else {
        return Ok(String::new());
    };
    if value.is_null() {
        return Ok(String::new());
    }
    let Some(reason) = value.as_str() else {
        return Err(text.transfer_reason_not_text.to_owned());
    };
    Ok(reason.chars().take(MAX_REASON_CHARS).collect())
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
                avatar_sha256: None,
                avatar_mime: None,
                avatar_size_bytes: None,
                avatar_version: None,
                avatar_border_color: None,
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

    fn offered_transfer_tools() -> Vec<Tool> {
        vec![Tool {
            name: NAME_TOOL.to_owned(),
            description: ToolsText::of(PromptLocale::En)
                .transfer_description
                .to_owned(),
            parameters: serde_json::json!({"type": "object"}),
        }]
    }

    #[test]
    fn situations_suffix_follows_the_locale() {
        let situations = "customer insists on a person; legal threat";
        let english = fill(
            ToolsText::of(PromptLocale::En).transfer_situations,
            &[situations],
        );
        assert_eq!(
            english,
            " Transfer when any of these situations applies: customer insists on a person; legal threat."
        );
        for locale in [PromptLocale::PtBr, PromptLocale::Es] {
            let text = ToolsText::of(locale);
            let expected = fill(text.transfer_situations, &[situations]);
            let mut agent = hot_agent();
            agent.locale = locale;
            agent.agent.jev_json =
                serde_json::json!({"handoff_situations": ["customer insists on a person", "legal threat"]})
                    .to_string();
            let mut offered = offered_transfer_tools();
            amend_offered(&mut offered, &agent, "whatsapp");
            assert!(
                offered[0].description.ends_with(&expected),
                "{locale:?}: {}",
                offered[0].description
            );
            assert_ne!(expected, english, "the suffix follows the locale");
        }
    }

    #[test]
    fn site_channel_removes_transfer_from_offered() {
        let mut offered = offered_transfer_tools();
        amend_offered(&mut offered, &hot_agent(), "site");
        assert!(
            offered.iter().all(|tool| tool.name != NAME_TOOL),
            "transfer must not be offered on the site channel: {offered:?}"
        );
    }

    #[test]
    fn non_site_channels_keep_transfer_when_handoff_is_configured() {
        for channel in ["whatsapp", "cli", "test", "web"] {
            let mut offered = offered_transfer_tools();
            amend_offered(&mut offered, &hot_agent(), channel);
            assert!(
                offered.iter().any(|tool| tool.name == NAME_TOOL),
                "transferir stays offered on the {channel} channel: {offered:?}"
            );
        }
    }
}
