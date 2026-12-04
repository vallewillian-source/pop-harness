use std::fmt;
use std::str::FromStr;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::{DomainError, DomainResult};
use crate::ids::FlowId;

macro_rules! define_text_enum {
    (
        $(#[$meta:meta])*
        $name:ident, field: $field:literal,
        $(
            $(#[$vmeta:meta])*
            $variant:ident => $text:literal
        ),+ $(,)?
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name {
            $(
                $(#[$vmeta])*
                $variant,
            )+
        }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            pub fn as_text(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)+
                }
            }

            pub fn from_text(value: &str) -> DomainResult<Self> {
                match value {
                    $($text => Ok(Self::$variant),)+
                    other => Err(DomainError::Validation {
                        field: $field,
                        reason: format!(
                            "unknown value `{other}`; accepted: {}",
                            Self::ALL
                                .iter()
                                .map(|variant| variant.as_text())
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    }),
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_text())
            }
        }

        impl FromStr for $name {
            type Err = DomainError;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                Self::from_text(text)
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_text())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let text = String::deserialize(deserializer)?;
                Self::from_text(&text).map_err(D::Error::custom)
            }
        }
    };
}

define_text_enum!(
    RecordStatus, field: "case_status",
    Open => "open",
    Closed => "closed",
);

define_text_enum!(
    ClosedBy, field: "closed_by",
    Customer => "customer",
    Agent => "agent",
    Attendant => "attendant",
    Admin => "admin",
    Flow => "flow",
    System => "system",
    Migration => "migration",
);

define_text_enum!(
    ExecutionStatus, field: "execution_status",
    Active => "active",
    Completed => "completed",
    Abandoned => "abandoned",
    Failed => "failed",
);

define_text_enum!(
    StepStatus, field: "step_status",
    Pending => "pending",
    Partial => "partial",
    Completed => "completed",
);

define_text_enum!(
    ActionActor, field: "action_actor",
    Agent => "agent",
    Attendant => "attendant",
);

define_text_enum!(
    EventActor, field: "event_actor",
    Agent => "agent",
    Attendant => "attendant",
    System => "system",
    Jev => "jev",
    Admin => "admin",
);

define_text_enum!(
    RecordEventKind, field: "case_event_kind",
    RecordOpened => "case_opened",
    FlowStarted => "flow_started",
    StepEntered => "step_entered",
    FieldsFilled => "fields_filled",
    ActionExecuted => "action_executed",
    DecisionResolved => "decision_resolved",
    StepCompleted => "step_completed",
    EffectCreated => "effect_created",
    EffectSent => "effect_sent",
    EffectFailed => "effect_failed",
    ExecutionCompleted => "execution_completed",
    ExecutionAbandoned => "execution_abandoned",
    ExecutionFailed => "execution_failed",
    ServiceTransferred => "service_transferred",
    RecordClosed => "case_closed",
);

define_text_enum!(
    EffectState, field: "effect_state",
    Pending => "pending",
    Sending => "sending",
    Sent => "sent",
    Failed => "failed",
);

define_text_enum!(
    FieldKind, field: "field_kind",
    Text => "text",
    Number => "number",
    Data => "data",
    Boolean => "boolean",
    Option => "option",
    Attachment => "attachment",
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowTrigger {
    pub id: FlowId,
    pub slug: String,
    pub when: String,
    #[serde(default)]
    pub not_when: Option<String>,
    #[serde(default)]
    pub examples: Vec<String>,
}

impl FlowTrigger {
    pub fn new(id: FlowId, slug: impl Into<String>, when: impl Into<String>) -> Self {
        Self {
            id,
            slug: slug.into(),
            when: when.into(),
            not_when: None,
            examples: Vec::new(),
        }
    }

    pub fn with_not_when(mut self, not_when: impl Into<String>) -> Self {
        self.not_when = Some(not_when.into());
        self
    }

    pub fn with_examples<I, S>(mut self, examples: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.examples = examples.into_iter().map(Into::into).collect();
        self
    }

    pub fn validate(&self) -> DomainResult<()> {
        if self.slug.trim().is_empty() {
            return Err(DomainError::Validation {
                field: "trigger.slug",
                reason: "the flow needs a slug for Jev to choose it".to_owned(),
            });
        }
        if self.when.trim().is_empty() {
            return Err(DomainError::Validation {
                field: "trigger.when",
                reason: "without the positive criterion Jev cannot choose this flow".to_owned(),
            });
        }
        if self
            .examples
            .iter()
            .any(|example| example.trim().is_empty())
        {
            return Err(DomainError::Validation {
                field: "trigger.examples",
                reason: "a blank example does not help Jev: remove it or write the line".to_owned(),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use serde::de::IntoDeserializer;
    use serde::de::value::{Error as ValueError, StrDeserializer};
    use uuid::Uuid;

    use super::*;
    use crate::ids::{EffectId, ExecutionId, RecordEventId, RecordId, RevisionId};

    const UUID_V4: &str = "f47ac10b-58cc-4372-a567-0e02b2c3d479";

    macro_rules! checks_round_trip {
        ($name:ident) => {{
            assert!(!$name::ALL.is_empty(), "empty closed list");
            for variant in $name::ALL {
                let text = variant.as_text();
                let read_back = $name::from_text(text)
                    .unwrap_or_else(|error| panic!("`{text}` refused: {error}"));
                assert_eq!(
                    read_back, *variant,
                    "text `{text}` came back as another variant"
                );
                assert_eq!(variant.to_string(), text, "Display diverges from as_text");
                assert_eq!(
                    text.parse::<$name>()
                        .expect("FromStr accepts the canonical text"),
                    *variant
                );
            }
            let mut texts: Vec<&str> = $name::ALL.iter().map(|v| v.as_text()).collect();
            texts.sort_unstable();
            let total = texts.len();
            texts.dedup();
            assert_eq!(
                texts.len(),
                total,
                "repeated text in the list of {}",
                stringify!($name)
            );
        }};
    }

    #[test]
    fn each_enum_round_trips_text() {
        checks_round_trip!(RecordStatus);
        checks_round_trip!(ClosedBy);
        checks_round_trip!(ExecutionStatus);
        checks_round_trip!(StepStatus);
        checks_round_trip!(ActionActor);
        checks_round_trip!(EventActor);
        checks_round_trip!(RecordEventKind);
        checks_round_trip!(EffectState);
        checks_round_trip!(FieldKind);
    }

    macro_rules! checks_rejection {
        ($name:ident, $field:literal) => {{
            let error = $name::from_text("value_that_does_not_exist")
                .expect_err("an unknown value must be refused");
            match &error {
                DomainError::Validation { field, reason } => {
                    assert_eq!(field, &$field, "error field");
                    assert!(
                        reason.contains("value_that_does_not_exist"),
                        "reason without the value: {reason}"
                    );
                    assert!(
                        reason.contains($name::ALL[0].as_text()),
                        "reason without the accepted list: {reason}"
                    );
                }
                other => panic!("unexpected error: {other:?}"),
            }
            assert!(
                "value_that_does_not_exist".parse::<$name>().is_err(),
                "FromStr must refuse it like from_text"
            );
        }};
    }

    #[test]
    fn each_enum_rejects_unknown_with_accepted_list() {
        checks_rejection!(RecordStatus, "case_status");
        checks_rejection!(ClosedBy, "closed_by");
        checks_rejection!(ExecutionStatus, "execution_status");
        checks_rejection!(StepStatus, "step_status");
        checks_rejection!(ActionActor, "action_actor");
        checks_rejection!(EventActor, "event_actor");
        checks_rejection!(RecordEventKind, "case_event_kind");
        checks_rejection!(EffectState, "effect_state");
        checks_rejection!(FieldKind, "field_kind");
    }

    macro_rules! checks_json {
        ($name:ident, $text:literal, $variant:ident) => {{
            let json = serde_json::to_value($name::$variant).expect("serializes");
            assert_eq!(json, serde_json::json!($text));

            let read_back: $name = serde_json::from_value(json).expect("deserializes");
            assert_eq!(read_back, $name::$variant);

            let wrong: Result<$name, _> = serde_json::from_value(serde_json::json!("other"));
            assert!(
                wrong.is_err(),
                "JSON with a value outside the list must fail"
            );
        }};
    }

    #[test]
    fn json_uses_the_same_column_text() {
        checks_json!(RecordStatus, "open", Open);
        checks_json!(RecordStatus, "closed", Closed);
        checks_json!(ExecutionStatus, "active", Active);
        checks_json!(StepStatus, "completed", Completed);
        checks_json!(ClosedBy, "migration", Migration);
        checks_json!(ActionActor, "attendant", Attendant);
        checks_json!(EventActor, "jev", Jev);
        checks_json!(RecordEventKind, "decision_resolved", DecisionResolved);
        checks_json!(EffectState, "sending", Sending);
        checks_json!(FieldKind, "boolean", Boolean);
    }

    #[test]
    fn deserialize_rejects_unknown_text() {
        let inbound: StrDeserializer<'_, ValueError> = "opened".into_deserializer();
        let error = RecordStatus::deserialize(inbound).expect_err("`opened` is a label, not text");
        assert!(
            error.to_string().contains("unknown value"),
            "error: {error}"
        );
    }

    #[test]
    fn actors_do_not_accept_customer() {
        for text in ["cliente", "client", "provider", "operator", "customer"] {
            assert!(
                ActionActor::from_text(text).is_err(),
                "ActionActor accepted `{text}`"
            );
            assert!(
                EventActor::from_text(text).is_err(),
                "EventActor accepted `{text}`"
            );
        }
    }

    #[test]
    fn module_ids_round_trip_and_reject_wrong_version() {
        macro_rules! checks_id {
            ($name:ident) => {{
                let id = $name::generate();
                let text = id.to_string();
                assert_eq!(text.parse::<$name>().expect("round trip"), id);
                assert_eq!(text.len(), 36, "textual form of a UUID");

                let error = UUID_V4
                    .parse::<$name>()
                    .expect_err("UUID v4 must be refused");
                assert!(
                    matches!(error, DomainError::InvalidId { .. }),
                    "unexpected error: {error:?}"
                );
            }};
        }

        checks_id!(RecordId);
        checks_id!(FlowId);
        checks_id!(RevisionId);
        checks_id!(ExecutionId);
        checks_id!(RecordEventId);
        checks_id!(EffectId);

        let uuid = Uuid::now_v7();
        assert!(RecordId::from_uuid(uuid).is_ok());
        assert_eq!(
            FlowId::from_uuid(uuid)
                .expect("same UUID, right type")
                .as_uuid(),
            uuid
        );
    }

    #[test]
    fn trigger_round_trips_json() {
        let trigger = FlowTrigger::new(
            FlowId::generate(),
            "schedule_visit",
            "customer wants to book a visit",
        )
        .with_not_when("customer already has a visit booked")
        .with_examples(["I wanted to book a visit", "do you have a slot tomorrow?"]);
        trigger.validate().expect("well-formed trigger");

        let json = serde_json::to_value(&trigger).expect("serializes");
        assert_eq!(json["slug"], serde_json::json!("schedule_visit"));
        assert_eq!(
            json["not_when"],
            serde_json::json!("customer already has a visit booked")
        );
        let read_back: FlowTrigger = serde_json::from_value(json).expect("deserializes");
        assert_eq!(read_back, trigger);

        let min = serde_json::json!({
            "id": trigger.id,
            "slug": "schedule_visit",
            "when": "customer wants to book a visit"
        });
        let read_back: FlowTrigger = serde_json::from_value(min).expect("deserializes the minimum");
        assert_eq!(read_back.not_when, None);
        assert!(read_back.examples.is_empty());
    }

    #[test]
    fn trigger_rejects_empty_shape() {
        let id = FlowId::generate();

        let without_slug = FlowTrigger::new(id, "  ", "customer wants to book a visit");
        assert!(matches!(
            without_slug.validate(),
            Err(DomainError::Validation {
                field: "trigger.slug",
                ..
            })
        ));

        let without_criterion = FlowTrigger::new(id, "schedule_visit", "\t");
        assert!(matches!(
            without_criterion.validate(),
            Err(DomainError::Validation {
                field: "trigger.when",
                ..
            })
        ));

        let with_empty_example =
            FlowTrigger::new(id, "schedule_visit", "customer wants to book a visit")
                .with_examples(["I wanted to book a visit", " "]);
        assert!(matches!(
            with_empty_example.validate(),
            Err(DomainError::Validation {
                field: "trigger.examples",
                ..
            })
        ));
    }
}
