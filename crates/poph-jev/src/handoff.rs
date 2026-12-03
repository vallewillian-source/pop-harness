use std::collections::BTreeMap;
use std::time::Duration;

use poph_types::HandoffConfig;

use crate::types::Question;

pub const RISK_QUESTION_ID: &str = "risco_imediato";
pub const NO_RISK: &str = "nenhum";
pub const INGESTION_RISK: &str = "ingestao_contato_produto";
pub const ANIMAL_RISK: &str = "animal_peconhento";
pub const OTHER_RISK: &str = "outro_risco_saude";

pub const RISK_TYPES: [&str; 3] = [INGESTION_RISK, ANIMAL_RISK, OTHER_RISK];

pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(4);

const INSTRUCTIONS: &str = "The conversation has ALREADY been transferred to a human agent. \
Classify, from the customer's LAST message read in the previous context, whether there is an \
IMMEDIATE risk to anyone's health and of what type: the choice defines the first-aid guidance the \
customer receives while waiting. Judge what the customer DESCRIBES, not what they ask for. A \
request for a person, a complaint, billing, a quote and an ordinary question are not risk. In the \
absence of a clear health-risk signal, choose 'nenhum'.";

#[derive(Debug, Clone, PartialEq)]
pub struct HandoffGuidance {
    pub active: bool,
    pub confidence: f64,
    pub timeout: Duration,
    pub automatic_message: String,
    pub texts: BTreeMap<String, String>,
}

impl Default for HandoffGuidance {
    fn default() -> Self {
        Self::from_config(&HandoffConfig::default())
    }
}

impl HandoffGuidance {
    pub fn from_config(config: &HandoffConfig) -> Self {
        let mut texts = BTreeMap::new();
        texts.insert(
            INGESTION_RISK.to_owned(),
            config.guidance_product_ingestion.clone(),
        );
        texts.insert(
            ANIMAL_RISK.to_owned(),
            config.guidance_venomous_animal.clone(),
        );
        texts.insert(
            OTHER_RISK.to_owned(),
            config.guidance_other_health_risk.clone(),
        );
        Self {
            active: config.guidance_enabled,
            confidence: config.guidance_confidence.clamp(0.0, 1.0),
            timeout: Duration::from_secs(u64::from(config.guidance_timeout_seconds.max(1))),
            automatic_message: config.automatic_message.clone(),
            texts,
        }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn with_text(mut self, tipo: &str, texto: impl Into<String>) -> Self {
        self.texts.insert(tipo.to_owned(), texto.into());
        self
    }

    pub fn texto(&self, tipo: &str) -> &str {
        self.texts.get(tipo).map(String::as_str).unwrap_or("")
    }

    pub fn question(&self) -> Question {
        risk_question()
    }

    pub fn reliable_type(&self, resultado: &GuidanceResult) -> Option<String> {
        if !self.active || !resultado.queried || resultado.failure.is_some() {
            return None;
        }
        let tipo = resultado.tipo.as_deref()?;
        if !RISK_TYPES.contains(&tipo) {
            return None;
        }
        if resultado.confidence < self.confidence {
            return None;
        }
        if self.texto(tipo).trim().is_empty() {
            return None;
        }
        Some(tipo.to_owned())
    }

    pub fn compose(&self, tipo: Option<&str>) -> String {
        let automatic_message = self.automatic_message.clone();
        match tipo {
            Some(tipo) if !self.texto(tipo).trim().is_empty() => {
                format!("{}\n\n{automatic_message}", self.texto(tipo))
            }
            _ => automatic_message,
        }
    }
}

pub fn risk_question() -> Question {
    Question::choice(INSTRUCTIONS, options())
}

fn options() -> BTreeMap<String, String> {
    let mut options = BTreeMap::new();
    options.insert(
        NO_RISK.to_owned(),
        "The conversation does not indicate an immediate risk to anyone's health: request for an \
         agent/person, complaint, billing, quote, scheduling, ordinary question, a problem with a \
         service already done. Talking about a product, pest, poison or bait WITHOUT an exposed \
         person or a venomous animal present is also 'nenhum'."
            .to_owned(),
    );
    options.insert(
        INGESTION_RISK.to_owned(),
        "Someone swallowed, inhaled, touched or otherwise had contact with a chemical product, \
         poison, bait or insecticide — a child, an adult or a pet. Symptoms after exposure \
         (vomiting, burning, malaise) also fall here."
            .to_owned(),
    );
    options.insert(
        ANIMAL_RISK.to_owned(),
        "A scorpion, spider, snake, bee/wasp or another venomous animal is present at the location \
         or stung someone. It counts even if nobody has been stung yet (animal in the crib, in the \
         yard, inside the house)."
            .to_owned(),
    );
    options.insert(
        OTHER_RISK.to_owned(),
        "An immediate risk to health or life that is not ingestion/contact with a product nor a \
         venomous animal: shortness of breath, seizure, fainting, chest pain, bleeding, burn, a \
         severe allergic reaction, sudden malaise."
            .to_owned(),
    );
    options
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GuidanceResult {
    pub queried: bool,
    pub tipo: Option<String>,
    pub confidence: f64,
    pub ms: u64,
    pub tokens: u64,
    pub failure: Option<String>,
}

impl GuidanceResult {
    pub fn not_queried(motivo: impl Into<String>) -> Self {
        Self {
            queried: false,
            failure: Some(motivo.into()),
            ..Self::default()
        }
    }

    pub fn failed(&self) -> bool {
        self.failure.is_some()
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "consultado": self.queried,
            "tipo": self.tipo,
            "confianca": self.confidence,
            "ms": self.ms,
            "tokens": self.tokens,
            "falha": self.failure,
        })
    }

    pub fn summary(&self) -> String {
        if let Some(failure) = &self.failure {
            return format!("risk not classified ({failure})");
        }
        format!(
            "risk={} (confidence {:.2})",
            self.tipo.as_deref().unwrap_or("—"),
            self.confidence
        )
    }
}
