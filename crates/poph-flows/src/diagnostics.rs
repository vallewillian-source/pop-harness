use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Code {
    Syntax,
    SourceTooLarge,
    Dialect,
    LoadLimit,
    InvalidTopLevel,
    WrongType,
    UnknownName,
    MissingFlow,
    MissingArgument,
    UnknownArgument,
    InvalidId,
    DuplicateId,
    UnknownDestination,
    DivergentEnd,
    UnknownRequirement,
    InvalidOptions,
    InvalidRuleOrActor,
    UnknownType,
    MalformedCombinator,
    UnknownField,
    DecisionCycle,
    InvalidDef,
    InvalidVariable,
    ForbiddenInterpolation,
    NodeLimit,
    InvalidNumber,
    StageWithoutAction,
    Unreachable,
    UnusedField,
    OutsideOptions,
    ContradictoryCondition,
    TriggerWithoutExamples,
    TriggerWithoutNegative,
    NotificationWithoutVariable,
    VariableWithoutField,
    TextComparison,
    UnusedDef,
    ActorWithoutAction,
    VariableFromOwnStep,
    LongText,
    UnknownDepartment,
    InvalidEffect,
    DocumentDeclaration,
    DocumentUnavailable,
    DocumentFieldUnmapped,
    UnknownSource,
    IncompatibleSource,
    ComponentRoute,
    OptionalSource,
}

impl Code {
    pub const ALL: &'static [Self] = &[
        Self::Syntax,
        Self::SourceTooLarge,
        Self::Dialect,
        Self::LoadLimit,
        Self::InvalidTopLevel,
        Self::WrongType,
        Self::UnknownName,
        Self::MissingFlow,
        Self::MissingArgument,
        Self::UnknownArgument,
        Self::InvalidId,
        Self::DuplicateId,
        Self::UnknownDestination,
        Self::DivergentEnd,
        Self::UnknownRequirement,
        Self::InvalidOptions,
        Self::InvalidRuleOrActor,
        Self::UnknownType,
        Self::MalformedCombinator,
        Self::UnknownField,
        Self::DecisionCycle,
        Self::InvalidDef,
        Self::InvalidVariable,
        Self::ForbiddenInterpolation,
        Self::NodeLimit,
        Self::InvalidNumber,
        Self::StageWithoutAction,
        Self::Unreachable,
        Self::UnusedField,
        Self::OutsideOptions,
        Self::ContradictoryCondition,
        Self::TriggerWithoutExamples,
        Self::TriggerWithoutNegative,
        Self::NotificationWithoutVariable,
        Self::VariableWithoutField,
        Self::TextComparison,
        Self::UnusedDef,
        Self::ActorWithoutAction,
        Self::VariableFromOwnStep,
        Self::LongText,
        Self::UnknownDepartment,
        Self::InvalidEffect,
        Self::DocumentDeclaration,
        Self::DocumentUnavailable,
        Self::DocumentFieldUnmapped,
        Self::UnknownSource,
        Self::IncompatibleSource,
        Self::ComponentRoute,
        Self::OptionalSource,
    ];

    pub fn from_compiler() -> impl Iterator<Item = Self> {
        Self::ALL.iter().copied().filter(|code| {
            !matches!(
                code,
                Self::UnknownDepartment | Self::DocumentUnavailable | Self::DocumentFieldUnmapped
            )
        })
    }

    pub fn as_text(self) -> &'static str {
        match self {
            Self::Syntax => "FLX01",
            Self::SourceTooLarge => "FLX02",
            Self::Dialect => "FLX03",
            Self::LoadLimit => "FLX04",
            Self::InvalidTopLevel => "FLX05",
            Self::WrongType => "FLX06",
            Self::UnknownName => "FLX07",
            Self::MissingFlow => "FLX10",
            Self::MissingArgument => "FLX11",
            Self::UnknownArgument => "FLX12",
            Self::InvalidId => "FLX13",
            Self::DuplicateId => "FLX14",
            Self::UnknownDestination => "FLX15",
            Self::DivergentEnd => "FLX16",
            Self::UnknownRequirement => "FLX17",
            Self::InvalidOptions => "FLX18",
            Self::InvalidRuleOrActor => "FLX19",
            Self::UnknownType => "FLX20",
            Self::MalformedCombinator => "FLX21",
            Self::UnknownField => "FLX22",
            Self::DecisionCycle => "FLX23",
            Self::InvalidDef => "FLX24",
            Self::InvalidVariable => "FLX25",
            Self::ForbiddenInterpolation => "FLX26",
            Self::NodeLimit => "FLX27",
            Self::InvalidNumber => "FLX28",
            Self::StageWithoutAction => "FLX51",
            Self::Unreachable => "FLX52",
            Self::UnusedField => "FLX53",
            Self::OutsideOptions => "FLX54",
            Self::ContradictoryCondition => "FLX55",
            Self::TriggerWithoutExamples => "FLX56",
            Self::TriggerWithoutNegative => "FLX57",
            Self::NotificationWithoutVariable => "FLX58",
            Self::VariableWithoutField => "FLX59",
            Self::TextComparison => "FLX60",
            Self::UnusedDef => "FLX61",
            Self::ActorWithoutAction => "FLX62",
            Self::VariableFromOwnStep => "FLX63",
            Self::LongText => "FLX64",
            Self::UnknownDepartment => "FLX65",
            Self::InvalidEffect => "FLX29",
            Self::DocumentDeclaration => "FLX30",
            Self::DocumentUnavailable => "FLX31",
            Self::DocumentFieldUnmapped => "FLX32",
            Self::UnknownSource => "FLX33",
            Self::IncompatibleSource => "FLX34",
            Self::ComponentRoute => "FLX35",
            Self::OptionalSource => "FLX66",
        }
    }

    pub fn from_text(text: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|c| c.as_text() == text)
    }
}

impl fmt::Display for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_text())
    }
}

impl FromStr for Code {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_text(s).ok_or(())
    }
}

impl Serialize for Code {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_text())
    }
}

impl<'de> Deserialize<'de> for Code {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Self::from_text(&text).ok_or_else(|| {
            serde::de::Error::custom(format!("code `{text}` does not exist in the closed list"))
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    #[serde(rename = "error")]
    Error,
    #[serde(rename = "warning")]
    Warning,
}

impl Severity {
    pub fn as_text(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_text())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub code: Code,
    pub severity: Severity,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

impl Diagnostic {
    pub fn error(
        code: Code,
        message: impl Into<String>,
        line_number: u32,
        column_number: u32,
    ) -> Self {
        Self {
            code,
            severity: Severity::Error,
            message: message.into(),
            line: Some(line_number),
            column: Some(column_number),
            path: None,
        }
    }

    pub fn warning(
        code: Code,
        message: impl Into<String>,
        line_number: u32,
        column_number: u32,
    ) -> Self {
        Self {
            code,
            severity: Severity::Warning,
            message: message.into(),
            line: Some(line_number),
            column: Some(column_number),
            path: None,
        }
    }

    pub fn error_at(code: Code, message: impl Into<String>, node: impl Into<String>) -> Self {
        Self {
            code,
            severity: Severity::Error,
            message: message.into(),
            line: None,
            column: None,
            path: Some(node.into()),
        }
    }

    pub fn warning_at(code: Code, message: impl Into<String>, node: impl Into<String>) -> Self {
        Self {
            code,
            severity: Severity::Warning,
            message: message.into(),
            line: None,
            column: None,
            path: Some(node.into()),
        }
    }

    pub fn line(&self) -> Option<u32> {
        self.line
    }

    pub fn column(&self) -> Option<u32> {
        self.column
    }

    pub fn path(&self) -> Option<&str> {
        self.path.as_deref()
    }

    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.path, self.line, self.column) {
            (Some(node), _, _) => write!(
                f,
                "{}: {}: {} (at node {})",
                self.severity, self.code, self.message, node
            ),
            (None, Some(line_number), Some(column_number)) => write!(
                f,
                "{}: {}: {} (line {}, column {})",
                self.severity, self.code, self.message, line_number, column_number
            ),
            _ => write!(f, "{}: {}: {}", self.severity, self.code, self.message),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_list_has_the_49_document_codes() {
        assert_eq!(Code::ALL.len(), 49);
        assert_eq!(Code::from_compiler().count(), 46);
        assert!(!Code::from_compiler().any(|c| c == Code::UnknownDepartment));
        assert!(!Code::from_compiler().any(|c| c == Code::DocumentUnavailable));
        assert!(!Code::from_compiler().any(|c| c == Code::DocumentFieldUnmapped));
    }

    #[test]
    fn each_code_round_trips_through_text_and_refuses_unknown() {
        for code in Code::ALL {
            let text = code.as_text();
            assert_eq!(Code::from_text(text), Some(*code), "ida e volta de {text}");
            assert_eq!(Code::from_str(text), Ok(*code));
            assert_eq!(code.to_string(), text);
            let json = serde_json::to_string(code).unwrap();
            assert_eq!(json, format!("\"{text}\""));
        }
        assert_eq!(Code::from_text("FLX99"), None);
        assert!(serde_json::from_str::<Code>("\"FLX99\"").is_err());
    }

    #[test]
    fn code_texts_are_distinct() {
        let mut seen: Vec<&str> = Code::ALL.iter().map(|c| c.as_text()).collect();
        let total = seen.len();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), total, "two codes with the same text");
    }

    #[test]
    fn diagnostic_shows_severity_code_and_position() {
        let d = Diagnostic::error(Code::UnknownArgument, "`obligatorio` does not exist", 3, 7);
        assert_eq!(
            d.to_string(),
            "error: FLX12: `obligatorio` does not exist (line 3, column 7)"
        );
        assert!(d.is_error());
        assert!(!Diagnostic::warning(Code::LongText, "longo", 1, 1).is_error());
    }

    #[test]
    fn ir_diagnostic_points_at_the_node_and_not_at_a_line() {
        let d = Diagnostic::error_at(
            Code::UnknownDestination,
            "the action goes to `later`, which does not exist",
            "steps[0] (id \"collect\") > actions[1] > goes_to",
        );
        assert_eq!(
            d.path(),
            Some("steps[0] (id \"collect\") > actions[1] > goes_to")
        );
        assert_eq!((d.line(), d.column()), (None, None));
        assert_eq!(
            d.to_string(),
            "error: FLX15: the action goes to `later`, which does not exist (at node steps[0] (id \"collect\") > actions[1] > goes_to)"
        );
        let json = serde_json::to_string(&d).unwrap();
        assert!(!json.contains("line"), "{json}");
        assert!(json.contains("\"path\""), "{json}");
        let round_tripped: Diagnostic = serde_json::from_str(&json).unwrap();
        assert_eq!(round_tripped, d);
    }

    #[test]
    fn text_diagnostic_round_trips_in_json_without_path() {
        let d = Diagnostic::warning(Code::UnusedField, "nobody uses the field", 7, 3);
        let json = serde_json::to_string(&d).unwrap();
        assert!(json.contains("\"line\":7"), "{json}");
        assert!(!json.contains("path"), "{json}");
        assert_eq!(serde_json::from_str::<Diagnostic>(&json).unwrap(), d);
    }
}
