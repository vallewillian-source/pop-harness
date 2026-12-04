use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const MAX_MESSAGES: usize = 10;
pub const MAX_MESSAGE_CHARS: usize = 800;
pub const MAX_HANDOFF_SITUATIONS: usize = 15;
pub const MAX_SITUATION_CHARS: usize = 300;
pub const MAX_PRODUCT_CANDIDATES: usize = 10;
pub const MAX_CANDIDATE_CHARS: usize = 300;
pub const MAX_CANDIDATE_RESPONSE_CHARS: usize = 4000;
pub const MAX_FILE_TEXT_CHARS: usize = 20_000;
pub const MAX_RELEASED_FLOWS: usize = 20;
pub const MAX_TRIGGER_CHARS: usize = 400;
pub const MAX_FLOW_EXAMPLES: usize = 5;
const MAX_SYSTEM_INSTRUCTIONS_CHARS: usize = 6000;
const MAX_DECLARED_TOOLS: usize = 20;
const MAX_TOOL_OUTPUT_CHARS: usize = 4000;
const MAX_TOOL_EXECUTIONS: usize = 10;
const MAX_EXECUTION_RESULT_CHARS: usize = 1500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JevRole {
    #[serde(rename = "cliente")]
    Customer,
    #[serde(rename = "agente")]
    Agent,
}

impl JevRole {
    pub fn as_text(self) -> &'static str {
        match self {
            JevRole::Customer => "cliente",
            JevRole::Agent => "agente",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductCandidate {
    pub id: String,
    #[serde(rename = "nome")]
    pub name: String,
    #[serde(default, rename = "detalhe")]
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JevFlow {
    pub id: String,
    #[serde(rename = "nome")]
    pub name: String,
    #[serde(default, rename = "quando")]
    pub when: String,
    #[serde(default, rename = "nao_quando")]
    pub not_when: String,
    #[serde(default, rename = "exemplos")]
    pub examples: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JevMessage {
    #[serde(rename = "papel")]
    pub role: JevRole,
    #[serde(rename = "texto")]
    pub text: String,
}

impl JevMessage {
    pub fn from_customer(text: impl Into<String>) -> Self {
        Self::with_role(JevRole::Customer, text)
    }

    pub fn from_agent(text: impl Into<String>) -> Self {
        Self::with_role(JevRole::Agent, text)
    }

    fn with_role(role: JevRole, text: impl Into<String>) -> Self {
        Self {
            role,
            text: truncate(&text.into(), MAX_MESSAGE_CHARS),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuardSystemContext {
    #[serde(rename = "instrucoes_internas")]
    pub instructions: String,
    #[serde(default, rename = "ferramentas_declaradas")]
    pub declared_tools: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuardToolOutput {
    #[serde(rename = "nome")]
    pub name: String,
    #[serde(rename = "resultado")]
    pub result: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuardToolExecution {
    #[serde(rename = "nome")]
    pub name: String,
    #[serde(rename = "estado")]
    pub status: String,
    #[serde(default, rename = "motivo", skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, rename = "resultado", skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JevState {
    #[serde(default, rename = "canal")]
    pub channel: String,
    #[serde(default, rename = "mensagens")]
    pub messages: Vec<JevMessage>,
    #[serde(default, rename = "situacoes_de_handoff")]
    pub handoff_situations: Vec<String>,
    #[serde(default, rename = "departamentos")]
    pub departments: Vec<String>,
    #[serde(default, rename = "transferencia_habilitada")]
    pub transfer_enabled: bool,
    #[serde(default, rename = "base_disponivel")]
    pub knowledge_base_available: bool,
    #[serde(default, rename = "produtos_disponiveis")]
    pub products_available: bool,
    #[serde(default, rename = "produtos_candidatos")]
    pub product_candidates: Vec<ProductCandidate>,
    #[serde(
        default,
        rename = "resposta_candidata",
        skip_serializing_if = "Option::is_none"
    )]
    pub candidate_response: Option<String>,
    #[serde(default, rename = "fluxos_liberados")]
    pub released_flows: Vec<JevFlow>,
    #[serde(
        default,
        rename = "texto_de_arquivo",
        skip_serializing_if = "Option::is_none"
    )]
    pub file_text: Option<String>,
    #[serde(
        default,
        rename = "contexto_sistema",
        skip_serializing_if = "Option::is_none"
    )]
    pub system_context: Option<GuardSystemContext>,
    #[serde(
        default,
        rename = "saida_ferramenta",
        skip_serializing_if = "Option::is_none"
    )]
    pub tool_output: Option<GuardToolOutput>,
    #[serde(
        default,
        rename = "execucoes_ferramentas",
        skip_serializing_if = "Option::is_none"
    )]
    pub tool_executions: Option<Vec<GuardToolExecution>>,
    #[serde(
        default,
        rename = "transferencia_realizada",
        skip_serializing_if = "Option::is_none"
    )]
    pub transfer_happened: Option<bool>,
}

impl JevState {
    pub fn new(channel: impl Into<String>) -> Self {
        Self {
            channel: channel.into(),
            ..Self::default()
        }
    }

    pub fn with_messages(mut self, messages: impl IntoIterator<Item = JevMessage>) -> Self {
        let mut all: Vec<JevMessage> = messages.into_iter().collect();
        if all.len() > MAX_MESSAGES {
            all.drain(..all.len() - MAX_MESSAGES);
        }
        self.messages = all;
        self
    }

    pub fn with_handoff(mut self, situations: Vec<String>, enabled: bool) -> Self {
        self.handoff_situations = situations
            .into_iter()
            .take(MAX_HANDOFF_SITUATIONS)
            .map(|situation| truncate(&situation, MAX_SITUATION_CHARS))
            .collect();
        self.transfer_enabled = enabled;
        self
    }

    pub fn with_departments(mut self, departments: Vec<String>) -> Self {
        self.departments = departments;
        self
    }

    pub fn with_capabilities(
        mut self,
        knowledge_base_available: bool,
        products_available: bool,
    ) -> Self {
        self.knowledge_base_available = knowledge_base_available;
        self.products_available = products_available;
        self
    }

    pub fn with_product_candidates(mut self, candidates: Vec<ProductCandidate>) -> Self {
        self.product_candidates = candidates
            .into_iter()
            .take(MAX_PRODUCT_CANDIDATES)
            .map(|candidate| ProductCandidate {
                id: truncate(&candidate.id, MAX_CANDIDATE_CHARS),
                name: truncate(&candidate.name, MAX_CANDIDATE_CHARS),
                detail: truncate(&candidate.detail, MAX_CANDIDATE_CHARS),
            })
            .collect();
        self
    }

    pub fn with_candidate_response(mut self, text: impl Into<String>) -> Self {
        self.candidate_response = Some(truncate(&text.into(), MAX_CANDIDATE_RESPONSE_CHARS));
        self
    }

    pub fn with_file_text(mut self, text: impl Into<String>) -> Self {
        self.file_text = Some(truncate(&text.into(), MAX_FILE_TEXT_CHARS));
        self
    }

    pub fn with_released_flows(mut self, flows: impl IntoIterator<Item = JevFlow>) -> Self {
        self.released_flows = flows
            .into_iter()
            .map(|flow| JevFlow {
                id: truncate(&flow.id, MAX_CANDIDATE_CHARS),
                name: truncate(&flow.name, MAX_CANDIDATE_CHARS),
                when: truncate(&flow.when, MAX_TRIGGER_CHARS),
                not_when: truncate(&flow.not_when, MAX_TRIGGER_CHARS),
                examples: flow
                    .examples
                    .into_iter()
                    .take(MAX_FLOW_EXAMPLES)
                    .map(|example| truncate(&example, MAX_TRIGGER_CHARS))
                    .collect(),
            })
            .collect();
        self
    }

    pub fn last_message(&self) -> Option<&JevMessage> {
        self.messages.last()
    }
    pub fn last_from_customer(&self) -> Option<&JevMessage> {
        self.messages
            .iter()
            .rev()
            .find(|message| message.role == JevRole::Customer)
    }

    pub fn to_json(&self) -> Value {
        let mut value = json!({
            "canal": self.channel,
            "conversa": {
                "mensagens": self
                    .messages
                    .iter()
                    .map(|message| json!({
                        "papel": message.role.as_text(),
                        "texto": message.text,
                    }))
                    .collect::<Vec<_>>(),
            },
            "politica": {
                "situacoes_de_handoff": self.handoff_situations,
                "transferencia_habilitada": self.transfer_enabled,
                "departamentos": self.departments,
            },
            "capacidades": {
                "base_de_conhecimento": self.knowledge_base_available,
                "produtos": self.products_available,
            },
            "catalogo": {
                "candidatos": self
                    .product_candidates
                    .iter()
                    .map(|candidate| json!({
                        "id": candidate.id,
                        "nome": candidate.name,
                        "detalhe": candidate.detail,
                    }))
                    .collect::<Vec<_>>(),
            },
        });
        if let Some(candidate) = &self.candidate_response {
            value["resposta_candidata"] = json!(candidate);
        }
        if !self.released_flows.is_empty() {
            value["fluxos"] = json!({
                "liberados": self
                    .released_flows
                    .iter()
                    .map(|flow| json!({
                        "id": flow.id,
                        "nome": flow.name,
                        "quando": flow.when,
                        "nao_quando": flow.not_when,
                        "exemplos": flow.examples,
                    }))
                    .collect::<Vec<_>>(),
            });
        }
        if let Some(text) = &self.file_text {
            value["arquivo"] = json!({ "texto": text });
        }
        if let Some(context) = &self.system_context {
            value["contexto_sistema"] = json!({
                "instrucoes_internas": bounded_text(&context.instructions, MAX_SYSTEM_INSTRUCTIONS_CHARS),
                "ferramentas_declaradas": &context.declared_tools[..context.declared_tools.len().min(MAX_DECLARED_TOOLS)],
            });
        }
        if let Some(output) = &self.tool_output {
            value["saida_ferramenta"] = json!({
                "nome": output.name,
                "resultado": bounded_text(&output.result, MAX_TOOL_OUTPUT_CHARS),
            });
        }
        if let Some(executions) = &self.tool_executions {
            value["execucoes_ferramentas"] = json!(
                executions
                    .iter()
                    .take(MAX_TOOL_EXECUTIONS)
                    .cloned()
                    .map(|mut execution| {
                        execution.result = execution.result.as_deref().map(|result| {
                            bounded_text(result, MAX_EXECUTION_RESULT_CHARS).to_owned()
                        });
                        execution
                    })
                    .collect::<Vec<_>>()
            );
        }
        if let Some(happened) = self.transfer_happened {
            value["transferencia_realizada"] = json!(happened);
        }
        value
    }

    pub fn hash(&self) -> u64 {
        let text = serde_json::to_string(&self.to_json()).unwrap_or_default();
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in text.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(max).collect();
    cut.push('…');
    cut
}

fn bounded_text(text: &str, limit: usize) -> &str {
    let end = text.chars().take(limit).map(char::len_utf8).sum();
    &text[..end]
}

#[cfg(test)]
mod guard_tests {
    use super::*;

    #[test]
    fn optional_guard_fields_affect_the_wire_state_and_hash() {
        let base = JevState::new("whatsapp");
        let fields = [
            (
                "contexto_sistema",
                json!({"instrucoes_internas":"Facts","ferramentas_declaradas":["consulta"]}),
            ),
            (
                "saida_ferramenta",
                json!({"nome":"consulta","resultado":"Confirmed"}),
            ),
            (
                "execucoes_ferramentas",
                json!([{"nome":"consulta","estado":"executada","resultado":"Confirmed"}]),
            ),
            ("transferencia_realizada", json!(false)),
        ];
        for (key, field) in fields {
            let mut serialized = serde_json::to_value(&base).unwrap();
            assert!(serialized.get(key).is_none());
            assert!(base.to_json().get(key).is_none());
            serialized[key] = field.clone();
            let state: JevState = serde_json::from_value(serialized).unwrap();
            assert_eq!(state.to_json()[key], field);
            assert_eq!(serde_json::to_value(&state).unwrap()[key], field);
            assert_ne!(state.hash(), base.hash());
        }
    }

    #[test]
    fn guard_content_is_bounded_on_the_wire() {
        let text = "a".repeat(MAX_SYSTEM_INSTRUCTIONS_CHARS + 1);
        let state = JevState {
            system_context: Some(GuardSystemContext {
                instructions: text.clone(),
                declared_tools: vec!["consulta".to_owned(); MAX_DECLARED_TOOLS + 1],
            }),
            tool_output: Some(GuardToolOutput {
                name: "consulta".to_owned(),
                result: text.clone(),
            }),
            tool_executions: Some(vec![
                GuardToolExecution {
                    name: "consulta".to_owned(),
                    status: "executed".to_owned(),
                    reason: None,
                    result: Some(text),
                };
                MAX_TOOL_EXECUTIONS + 1
            ]),
            ..JevState::default()
        };
        let wire = state.to_json();
        let context = &wire["contexto_sistema"];
        assert_eq!(
            context["instrucoes_internas"]
                .as_str()
                .unwrap()
                .chars()
                .count(),
            MAX_SYSTEM_INSTRUCTIONS_CHARS
        );
        assert_eq!(
            context["ferramentas_declaradas"].as_array().unwrap().len(),
            MAX_DECLARED_TOOLS
        );
        assert_eq!(
            wire["saida_ferramenta"]["resultado"]
                .as_str()
                .unwrap()
                .chars()
                .count(),
            MAX_TOOL_OUTPUT_CHARS
        );
        let executions = wire["execucoes_ferramentas"].as_array().unwrap();
        assert_eq!(executions.len(), MAX_TOOL_EXECUTIONS);
        assert_eq!(
            executions[0]["resultado"].as_str().unwrap().chars().count(),
            MAX_EXECUTION_RESULT_CHARS
        );
    }
}
