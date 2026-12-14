use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use poph_core::llm::Tool;
use poph_types::{AgentId, ConversationId, OrgId, ProductId, PromptLocale, TurnId};
use serde::Serialize;

pub type ToolFuture = Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'static>>;

#[derive(Debug, Clone)]
pub struct ToolContext {
    pub org: OrgId,
    pub conversation: ConversationId,
    pub agent: AgentId,
    pub turn: TurnId,
    pub locale: PromptLocale,
    pub usage: Arc<UseTools>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProductUsed {
    pub product: ProductId,
    pub name: String,
    pub price_cents: i64,
    pub price_text: String,
    pub unit: String,
    pub conditions: String,
}

#[derive(Debug, Default)]
pub struct UseTools {
    products: Mutex<Vec<ProductUsed>>,
}

impl UseTools {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn register_product(&self, product: ProductUsed) {
        let mut list = self
            .products
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if list
            .iter()
            .any(|current| current.product == product.product)
        {
            return;
        }
        list.push(product);
    }

    pub fn products(&self) -> Vec<ProductUsed> {
        self.products
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn empty(&self) -> bool {
        self.products
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .is_empty()
    }
}

pub const CAP_SUMMARY_TOOL: usize = 1024;

pub const MARK_OF_CUTOFF: &str = "…[truncated]";

pub const REASON_NOT_ENABLED: &str = "not_enabled";
pub const REASON_UNKNOWN: &str = "unknown";
pub const REASON_ARGUMENT_INVALID: &str = "argument_invalid";
pub const REASON_ERROR_OF_EXECUTION: &str = "execution_error";
pub const REASON_LIMIT_OF_CALLS: &str = "call_limit";
pub const REASON_OUTSIDE_DO_TURN: &str = "outside_turn";
pub const REASON_ALREADY_DONE: &str = "already_done";
pub const REASON_EXPLICIT_REQUEST_REQUIRED: &str = "explicit_request_required";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Executed,
    Refused(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CallRecorded {
    pub name: String,
    pub round: u32,
    pub order: u32,
    pub state: &'static str,
    pub reason: Option<&'static str>,
    pub duration_ms: u64,
    pub arguments: String,
    pub result: String,
}

#[derive(Debug, Default)]
pub struct RecordCalls {
    calls: Mutex<Vec<CallRecorded>>,
}

impl RecordCalls {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn register(
        &self,
        name: &str,
        round: u32,
        outcome: Outcome,
        duration: Duration,
        arguments: &serde_json::Value,
        result: &str,
    ) {
        let mut list = self.calls.lock().unwrap_or_else(|error| error.into_inner());
        let order = u32::try_from(list.len())
            .unwrap_or(u32::MAX)
            .saturating_add(1);
        let (state, reason) = match outcome {
            Outcome::Executed => ("executed", None),
            Outcome::Refused(reason) => ("refused", Some(reason)),
        };
        list.push(CallRecorded {
            name: name.to_owned(),
            round,
            order,
            state,
            reason,
            duration_ms: u64::try_from(duration.as_millis()).unwrap_or(u64::MAX),
            arguments: summary_of_arguments(arguments),
            result: cut(result),
        });
    }

    pub fn calls(&self) -> Vec<CallRecorded> {
        self.calls
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn for_json(&self) -> serde_json::Value {
        serde_json::to_value(self.calls()).unwrap_or_else(|_| serde_json::Value::Array(Vec::new()))
    }

    pub fn empty(&self) -> bool {
        self.calls
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .is_empty()
    }
}

pub fn record_turn(names: &[String], calls: &RecordCalls) -> String {
    serde_json::json!({
        "names": names,
        "calls": calls.for_json(),
    })
    .to_string()
}

pub fn summary_of_arguments(arguments: &serde_json::Value) -> String {
    cut(&draft(arguments).to_string())
}

fn draft(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => serde_json::Value::Object(
            map.iter()
                .map(|(key, value)| {
                    let value = if key_sensitive(key) {
                        serde_json::Value::String("[redigido]".to_owned())
                    } else {
                        draft(value)
                    };
                    (key.clone(), value)
                })
                .collect(),
        ),
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.iter().map(draft).collect())
        }
        other => other.clone(),
    }
}

fn key_sensitive(key: &str) -> bool {
    const SENSIVEIS: &[&str] = &[
        "senha",
        "token",
        "secret",
        "segredo",
        "chave",
        "password",
        "api_key",
        "apikey",
        "authorization",
        "credencial",
    ];
    let lowercase = key.to_lowercase();
    SENSIVEIS.iter().any(|word| lowercase.contains(word))
}

pub fn cut(text: &str) -> String {
    if text.chars().count() <= CAP_SUMMARY_TOOL {
        return text.to_owned();
    }
    let mut output: String = text.chars().take(CAP_SUMMARY_TOOL).collect();
    output.push_str(MARK_OF_CUTOFF);
    output
}

pub trait InternalTool: Send + Sync {
    fn name(&self) -> &'static str;
    fn description(&self) -> &'static str;
    fn parameters(&self) -> serde_json::Value;
    fn definition(&self, _locale: PromptLocale) -> Tool {
        Tool {
            name: self.name().to_owned(),
            description: self.description().to_owned(),
            parameters: self.parameters(),
        }
    }
    fn run(&self, context: ToolContext, arguments: serde_json::Value) -> ToolFuture;
}

pub trait ToolRegistry: Send + Sync {
    fn tool(&self, name: &str) -> Option<Arc<dyn InternalTool>>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct NoTools;

impl ToolRegistry for NoTools {
    fn tool(&self, _name: &str) -> Option<Arc<dyn InternalTool>> {
        None
    }
}

#[derive(Default, Clone)]
pub struct DefaultRegistry {
    tools: HashMap<String, Arc<dyn InternalTool>>,
}

impl DefaultRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, tool: Arc<dyn InternalTool>) {
        self.tools.insert(tool.name().to_owned(), tool);
    }

    pub fn with(mut self, tool: Arc<dyn InternalTool>) -> Self {
        self.register(tool);
        self
    }

    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.tools.keys().cloned().collect();
        names.sort();
        names
    }
}

impl ToolRegistry for DefaultRegistry {
    fn tool(&self, name: &str) -> Option<Arc<dyn InternalTool>> {
        self.tools.get(name).cloned()
    }
}

pub fn offered(
    registration: &dyn ToolRegistry,
    enabled: &[String],
    locale: PromptLocale,
) -> Vec<Tool> {
    enabled
        .iter()
        .filter_map(|name| registration.tool(name))
        .map(|tool| tool.definition(locale))
        .collect()
}

pub fn offered_for_channel(offered: &mut Vec<Tool>, channel: &str) {
    offered.retain(|tool| {
        !super::client_tools::is_client_tool(&tool.name)
            && !super::assistant_tools::is_query(&tool.name)
    });
    if channel == super::client_tools::CHANNEL_ASSISTANT {
        offered.extend(super::client_tools::definitions());
        offered.push(super::assistant_tools::definition());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Sempre;

    impl InternalTool for Sempre {
        fn name(&self) -> &'static str {
            "consultar_base"
        }

        fn description(&self) -> &'static str {
            "consulta a base"
        }

        fn parameters(&self) -> serde_json::Value {
            serde_json::json!({"type": "object"})
        }

        fn run(&self, _context: ToolContext, _arguments: serde_json::Value) -> ToolFuture {
            Box::pin(async { Ok("ok".to_owned()) })
        }
    }

    struct Record;

    impl ToolRegistry for Record {
        fn tool(&self, name: &str) -> Option<Arc<dyn InternalTool>> {
            (name == "consultar_base").then(|| Arc::new(Sempre) as Arc<dyn InternalTool>)
        }
    }

    #[test]
    fn without_record_not_oferece_nothing_same_enabled() {
        let list = offered(&NoTools, &["consultar_base".to_owned()], PromptLocale::En);
        assert!(list.is_empty());
    }

    #[test]
    fn oferece_so_o_that_this_enabled_exists() {
        let registration = Record;
        let list = offered(
            &registration,
            &[
                "consultar_base".to_owned(),
                "buscar_produto".to_owned(),
                "transferir".to_owned(),
            ],
            PromptLocale::En,
        );
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "consultar_base");
    }

    #[test]
    fn record_guard_execution_with_order_round() {
        let registration = RecordCalls::new();
        registration.register(
            "consultar_base",
            0,
            Outcome::Executed,
            Duration::from_millis(7),
            &serde_json::json!({"consulta": "deadline"}),
            "Deadline of 5 business days.",
        );
        let calls = registration.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, "consultar_base");
        assert_eq!(calls[0].round, 0);
        assert_eq!(calls[0].order, 1);
        assert_eq!(calls[0].state, "executed");
        assert_eq!(calls[0].reason, None);
        assert_eq!(calls[0].duration_ms, 7);
        assert!(calls[0].arguments.contains("deadline"));
        assert_eq!(calls[0].result, "Deadline of 5 business days.");
    }

    #[test]
    fn record_guard_refusal_with_reason() {
        let registration = RecordCalls::new();
        registration.register(
            "cart_add_item",
            1,
            Outcome::Refused(REASON_NOT_ENABLED),
            Duration::ZERO,
            &serde_json::Value::Null,
            "error: the `cart_add_item` tool is not enabled for this agent",
        );
        let calls = registration.calls();
        assert_eq!(calls[0].state, "refused");
        assert_eq!(calls[0].reason, Some(REASON_NOT_ENABLED));
        assert_eq!(calls[0].duration_ms, 0);
    }

    #[test]
    fn argument_with_name_of_secret_draft() {
        let summary = summary_of_arguments(&serde_json::json!({
            "termo": "cockroaches",
            "token": "segredo-abc",
            "api_key": "chave-xyz",
            "password": "senha-123",
            "aninhado": {"chave_de_acesso": "other-secret", "ok": "visivel"},
        }));
        assert!(summary.contains("cockroaches"));
        assert!(summary.contains("visivel"));
        assert!(summary.contains("[redigido]"));
        for forbidden in ["segredo-abc", "chave-xyz", "senha-123", "other-secret"] {
            assert!(
                !summary.contains(forbidden),
                "leaked `{forbidden}`: {summary}"
            );
        }
    }

    #[test]
    fn summary_cut_cap_with_mark() {
        let large = "a".repeat(CAP_SUMMARY_TOOL * 3);
        let summary = cut(&large);
        assert_eq!(
            summary.chars().count(),
            CAP_SUMMARY_TOOL + MARK_OF_CUTOFF.chars().count()
        );
        assert!(summary.ends_with(MARK_OF_CUTOFF));
        assert_eq!(cut("curto"), "curto");
    }

    #[test]
    fn assistant_channel_offers_query_and_other_channels_do_not() {
        let mut assistant = Vec::new();
        offered_for_channel(
            &mut assistant,
            super::super::client_tools::CHANNEL_ASSISTANT,
        );
        assert!(
            assistant
                .iter()
                .any(|tool| tool.name == super::super::assistant_tools::NAME_QUERY),
            "the assistant channel offers `query`"
        );
        let mut whatsapp = Vec::new();
        offered_for_channel(&mut whatsapp, "whatsapp");
        assert!(
            whatsapp
                .iter()
                .all(|tool| tool.name != super::super::assistant_tools::NAME_QUERY),
            "another channel does not offer `query`"
        );
    }

    #[test]
    fn record_turn_traz_names_calls() {
        let registration = RecordCalls::new();
        registration.register(
            "consultar_base",
            0,
            Outcome::Executed,
            Duration::ZERO,
            &serde_json::json!({}),
            "ok",
        );
        let json: serde_json::Value =
            serde_json::from_str(&record_turn(&["consultar_base".to_owned()], &registration))
                .expect("JSON do registro");
        assert_eq!(json["names"], serde_json::json!(["consultar_base"]));
        assert_eq!(json["calls"].as_array().expect("lista").len(), 1);
    }
}
