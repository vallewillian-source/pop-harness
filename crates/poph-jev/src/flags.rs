use std::collections::{BTreeMap, BTreeSet};

use poph_types::JevGates;

use crate::gate::{DEFAULT_CONFIDENCE, Thresholds};
use crate::types::{GuardId, IdGate};
use serde_json::Value;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GateOverrides {
    pub enabled: Option<bool>,
    pub g1: Option<bool>,
    pub g3: Option<bool>,
    pub g4: Option<bool>,
    pub g5: Option<bool>,
    pub g6: Option<bool>,
    pub g7: Option<bool>,
    pub g8: Option<bool>,
    pub g9: Option<bool>,
}

impl GateOverrides {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn only(gate: IdGate) -> Self {
        let mut overrides = Self {
            enabled: Some(true),
            g1: Some(false),
            g3: Some(false),
            g4: Some(false),
            g5: Some(false),
            g6: Some(false),
            g7: Some(false),
            g8: Some(false),
            g9: Some(false),
        };
        match gate {
            IdGate::G1 => overrides.g1 = Some(true),
            IdGate::G3 => overrides.g3 = Some(true),
            IdGate::G4 => overrides.g4 = Some(true),
            IdGate::G5 => overrides.g5 = Some(true),
            IdGate::G6 => overrides.g6 = Some(true),
            IdGate::G7 => overrides.g7 = Some(true),
            IdGate::G8 => overrides.g8 = Some(true),
            IdGate::G9 => overrides.g9 = Some(true),
        }
        overrides
    }

    pub fn from_json(text: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(text).ok()?;
        let object = value.as_object()?;
        let mut overrides = Self {
            enabled: object.get("active").and_then(Value::as_bool),
            ..Self::default()
        };
        let nested = object.get("gates").and_then(Value::as_object);
        for (field, value) in object {
            assign(&mut overrides, field, value.as_bool());
        }
        if let Some(gates) = nested {
            for (field, value) in gates {
                assign(&mut overrides, field, value.as_bool());
            }
        }
        if overrides.is_empty() {
            None
        } else {
            Some(overrides)
        }
    }

    pub fn with_base(&self, base: JevGates) -> JevGates {
        if self.enabled == Some(false) {
            return JevGates::default();
        }
        JevGates {
            g1: self.g1.unwrap_or(base.g1),
            g3: self.g3.unwrap_or(base.g3),
            g4: self.g4.unwrap_or(base.g4),
            g5: self.g5.unwrap_or(base.g5),
            g6: self.g6.unwrap_or(base.g6),
            g7: self.g7.unwrap_or(base.g7),
            g8: self.g8.unwrap_or(base.g8),
            g9: self.g9.unwrap_or(base.g9),
        }
    }
}

fn assign(overrides: &mut GateOverrides, field: &str, value: Option<bool>) {
    let Some(value) = value else { return };
    match field {
        "g1" => overrides.g1 = Some(value),
        "g3" => overrides.g3 = Some(value),
        "g4" => overrides.g4 = Some(value),
        "g5" => overrides.g5 = Some(value),
        "g6" => overrides.g6 = Some(value),
        "g7" => overrides.g7 = Some(value),
        "g8" => overrides.g8 = Some(value),
        "g9" => overrides.g9 = Some(value),
        _ => {}
    }
}

pub fn from_agent(jev_json: &str) -> Option<GateOverrides> {
    let text = jev_json.trim();
    if text.is_empty() || text == "{}" {
        return None;
    }
    GateOverrides::from_json(text)
}

pub fn handoff_situations_from_agent(jev_json: &str) -> Vec<String> {
    let Ok(value) = serde_json::from_str::<Value>(jev_json) else {
        return Vec::new();
    };
    value
        .get("handoff_situations")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

pub const MAX_FAREWELL_CHARS: usize = 500;

pub fn farewell_from_agent(jev_json: &str) -> Option<String> {
    let value: Value = serde_json::from_str(jev_json).ok()?;
    let text = value.get("farewell")?.as_str()?;
    Some(text.trim().chars().take(MAX_FAREWELL_CHARS).collect())
}

pub const MAX_SAFE_RESPONSE_CHARS: usize = 1000;

pub fn safe_response_from_agent(jev_json: &str) -> Option<String> {
    let value: Value = serde_json::from_str(jev_json).ok()?;
    let text = value.get("response_safe")?.as_str()?.trim();
    if text.is_empty() {
        return None;
    }
    Some(text.chars().take(MAX_SAFE_RESPONSE_CHARS).collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum G7Action {
    #[default]
    Record,
    DefaultReply,
    Transfer,
}

impl G7Action {
    pub fn as_text(self) -> &'static str {
        match self {
            G7Action::Record => "registrar",
            G7Action::DefaultReply => "responder_padrao",
            G7Action::Transfer => "transferir",
        }
    }
}

pub fn g7_action_from_agent(jev_json: &str) -> G7Action {
    let Ok(value) = serde_json::from_str::<Value>(jev_json) else {
        return G7Action::Record;
    };
    match value.get("g7_action").and_then(Value::as_str) {
        Some("responder_padrao") => G7Action::DefaultReply,
        Some("transferir") => G7Action::Transfer,
        _ => G7Action::Record,
    }
}

pub const MAX_G7_RESPONSE_CHARS: usize = 1000;

pub fn g7_response_from_agent(jev_json: &str) -> Option<String> {
    let value: Value = serde_json::from_str(jev_json).ok()?;
    let text = value.get("g7_response")?.as_str()?.trim();
    if text.is_empty() {
        return None;
    }
    Some(text.chars().take(MAX_G7_RESPONSE_CHARS).collect())
}

pub const DEFAULT_GUARD_THRESHOLDS: Thresholds = Thresholds {
    confidence: DEFAULT_CONFIDENCE,
    margin: 0.0,
};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GuardFlags {
    enabled: BTreeSet<GuardId>,
}

impl GuardFlags {
    pub fn is_enabled(&self, id: GuardId) -> bool {
        self.enabled.contains(&id)
    }

    pub fn none_enabled(&self) -> bool {
        self.enabled.is_empty()
    }

    fn set(&mut self, id: GuardId, enabled: bool) {
        if enabled {
            self.enabled.insert(id);
        } else {
            self.enabled.remove(&id);
        }
    }

    fn apply(&mut self, entries: &serde_json::Map<String, Value>) {
        for id in GuardId::ALL {
            if let Some(enabled) = entries.get(id.as_text()).and_then(Value::as_bool) {
                self.set(id, enabled);
            }
        }
    }
}

fn text_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GuardOverrides {
    pub flags: GuardFlags,
    pub risky_only: bool,
    pub safe_reply: Option<String>,
    pub action_tools: Vec<String>,
    pub sensitive_fields: Vec<String>,
    pub trusted_id_prefixes: Vec<String>,
    thresholds: BTreeMap<GuardId, Thresholds>,
}

impl GuardOverrides {
    pub fn from_json(text: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(text).ok()?;
        let entries = value.as_object()?;
        let mut flags = GuardFlags::default();
        if entries.get("active").and_then(Value::as_bool) != Some(false) {
            flags.apply(entries);
            if let Some(nested) = entries.get("guards").and_then(Value::as_object) {
                flags.apply(nested);
            }
        }
        let risky_only = entries
            .get("guards")
            .and_then(Value::as_object)
            .and_then(|nested| nested.get("risky_only"))
            .and_then(Value::as_bool)
            .or_else(|| entries.get("risky_only").and_then(Value::as_bool))
            .unwrap_or(false);

        let mut thresholds = BTreeMap::new();
        if let Some(nested) = entries.get("guard_thresholds").and_then(Value::as_object) {
            for id in GuardId::ALL {
                let Some(config) = nested.get(id.as_text()).and_then(Value::as_object) else {
                    continue;
                };
                let confidence = config.get("confidence").and_then(Value::as_f64);
                let margin = config.get("margin").and_then(Value::as_f64);
                if confidence.is_some() || margin.is_some() {
                    thresholds.insert(
                        id,
                        Thresholds::new(
                            confidence.unwrap_or(DEFAULT_GUARD_THRESHOLDS.confidence),
                            margin.unwrap_or(DEFAULT_GUARD_THRESHOLDS.margin),
                        ),
                    );
                }
            }
        }
        let safe_reply = entries
            .get("guard_safe_reply")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(|text| text.chars().take(MAX_SAFE_RESPONSE_CHARS).collect());

        Some(Self {
            flags,
            risky_only,
            safe_reply,
            action_tools: text_list(entries.get("action_tools")),
            sensitive_fields: text_list(entries.get("sensitive_fields")),
            trusted_id_prefixes: text_list(entries.get("trusted_id_prefixes")),
            thresholds,
        })
    }

    pub fn only(id: GuardId) -> Self {
        let mut overrides = Self::default();
        overrides.flags.set(id, true);
        overrides
    }

    pub fn thresholds(&self, id: GuardId) -> Option<Thresholds> {
        self.thresholds.get(&id).copied()
    }
}

#[cfg(test)]
mod guard_tests {
    use super::*;

    #[test]
    fn guards_require_explicit_enablement() {
        assert!(GuardFlags::default().none_enabled());
        assert!(
            GuardOverrides::from_json("{}")
                .unwrap()
                .flags
                .none_enabled()
        );
        assert!(GuardOverrides::from_json("[]").is_none());

        let config = GuardOverrides::from_json(
            r#"{"active":true,"gates":{"g1":true},"guard_2a_override":true,
                "guard_2c_indirect":true,"guards":{"guard_2a_override":false,
                "guard_2d_authority":true,"guard_unknown":true},
                "guard_thresholds":{"guard_2d_authority":{"confidence":0.8}},
                "action_tools":["start_exchange"," book_slot ",""],
                "sensitive_fields":["customer_name","customer_email"],
                "trusted_id_prefixes":["EX-","TR-","BK-"],
                "guard_safe_reply":"  I can help with your order.  "}"#,
        )
        .unwrap();

        assert_eq!(config.action_tools, vec!["start_exchange", "book_slot"]);
        assert_eq!(
            config.sensitive_fields,
            vec!["customer_name", "customer_email"]
        );
        assert_eq!(config.trusted_id_prefixes, vec!["EX-", "TR-", "BK-"]);
        assert!(!config.flags.is_enabled(GuardId::DirectOverride));
        assert!(config.flags.is_enabled(GuardId::IndirectInjection));
        assert!(config.flags.is_enabled(GuardId::FalseAuthority));
        assert!(!config.flags.is_enabled(GuardId::Jailbreak));
        assert_eq!(
            config.thresholds(GuardId::FalseAuthority),
            Some(Thresholds::new(0.8, 0.0))
        );
        assert_eq!(config.thresholds(GuardId::IndirectInjection), None);
        assert_eq!(
            config.safe_reply.as_deref(),
            Some("I can help with your order.")
        );
    }

    #[test]
    fn disabled_jev_turns_off_both_forms_of_guard_flags() {
        let config = GuardOverrides::from_json(
            r#"{"active":false,"guard_2a_override":true,"guards":{"guard_2d_authority":true}}"#,
        )
        .unwrap();
        assert!(config.flags.none_enabled());
    }

    #[test]
    fn risky_only_defaults_to_off_and_is_read_from_the_guards_object() {
        assert!(
            !GuardOverrides::from_json(r#"{"guard_2a_override":true}"#)
                .unwrap()
                .risky_only
        );
        assert!(
            !GuardOverrides::from_json(r#"{"guards":{"guard_2a_override":true}}"#)
                .unwrap()
                .risky_only
        );
        assert!(
            GuardOverrides::from_json(r#"{"guards":{"guard_2a_override":true,"risky_only":true}}"#)
                .unwrap()
                .risky_only
        );
        assert!(
            GuardOverrides::from_json(r#"{"risky_only":true}"#)
                .unwrap()
                .risky_only
        );
        assert!(!GuardOverrides::default().risky_only);
        assert!(!GuardOverrides::only(GuardId::DirectOverride).risky_only);
    }
}
