use crate::state::JevState;
use crate::types::{IdGate, JevResponse, Question};

pub const DEFAULT_CONFIDENCE: f64 = 0.7;
pub const DEFAULT_MARGIN: f64 = 0.1;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thresholds {
    pub confidence: f64,
    pub margin: f64,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            confidence: DEFAULT_CONFIDENCE,
            margin: DEFAULT_MARGIN,
        }
    }
}

impl Thresholds {
    pub fn new(confidence: f64, margin: f64) -> Self {
        Self {
            confidence: confidence.clamp(0.0, 1.0),
            margin: margin.clamp(0.0, 1.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecisionOrigin {
    Jev,
    Cache,
    Fallback,
}

impl DecisionOrigin {
    pub fn as_text(self) -> &'static str {
        match self {
            DecisionOrigin::Jev => "jev",
            DecisionOrigin::Cache => "cache",
            DecisionOrigin::Fallback => "fallback",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    pub gate: IdGate,
    pub choice: Option<String>,
    pub origin: DecisionOrigin,
    pub confidence: f64,
    pub margin: f64,
    pub reason: Option<String>,
    pub ms: u64,
    pub tokens: u64,
}

impl Decision {
    pub fn is_reliable(&self) -> bool {
        self.origin != DecisionOrigin::Fallback
    }

    pub fn fallback(gate: IdGate, choice: Option<&str>, reason: impl Into<String>) -> Self {
        Self {
            gate,
            choice: choice.map(str::to_owned),
            origin: DecisionOrigin::Fallback,
            confidence: 0.0,
            margin: 0.0,
            reason: Some(reason.into()),
            ms: 0,
            tokens: 0,
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "gate": self.gate.as_text(),
            "escolha": self.choice,
            "origem": self.origin.as_text(),
            "confianca": self.confidence,
            "margem": self.margin,
            "motivo": self.reason,
            "ms": self.ms,
            "tokens": self.tokens,
        })
    }
}

pub trait Gate: Send + Sync + std::fmt::Debug {
    fn id(&self) -> IdGate;

    fn applies(&self, state: &JevState) -> bool;

    fn question(&self, state: &JevState) -> Question;

    fn warning(&self, _state: &JevState) -> Option<String> {
        None
    }

    fn thresholds(&self) -> Thresholds {
        Thresholds::default()
    }

    fn interpret(
        &self,
        state: &JevState,
        response: Option<&JevResponse>,
        thresholds: Thresholds,
    ) -> Decision;
}

pub(crate) fn reliable_choice<'a>(
    response: Option<&'a JevResponse>,
    valid_options: &[String],
    thresholds: Thresholds,
    reason: &mut Option<String>,
) -> Option<&'a str> {
    let Some(response) = response else {
        *reason = Some("no response from the Jev".to_owned());
        return None;
    };
    let Some(choice) = response.choice.as_deref() else {
        *reason = Some("response without a choice (score/noul or empty)".to_owned());
        return None;
    };
    if !valid_options.iter().any(|valid| valid == choice) {
        *reason = Some(format!("choice outside the options: {choice}"));
        return None;
    }
    if response.confidence < thresholds.confidence {
        *reason = Some(format!(
            "confidence {:.2} below the threshold {:.2}",
            response.confidence, thresholds.confidence
        ));
        return None;
    }
    if response.margin() < thresholds.margin {
        *reason = Some(format!(
            "margin {:.2} below the threshold {:.2}",
            response.margin(),
            thresholds.margin
        ));
        return None;
    }
    Some(choice)
}
