use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::DomainError;

macro_rules! define_id {
    ($name:ident, $entity:literal) => {
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
        )]
        #[serde(into = "Uuid", try_from = "Uuid")]
        pub struct $name(Uuid);

        impl $name {
            pub fn generate() -> Self {
                Self(Uuid::now_v7())
            }

            pub fn from_uuid(uuid: Uuid) -> Result<Self, DomainError> {
                let version = uuid.get_version_num();
                if version == 7 {
                    Ok(Self(uuid))
                } else {
                    Err(DomainError::InvalidId {
                        entity: $entity,
                        value: uuid.to_string(),
                        reason: format!("version {version}, expected UUID v7"),
                    })
                }
            }

            pub fn as_uuid(&self) -> Uuid {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.0, f)
            }
        }

        impl FromStr for $name {
            type Err = DomainError;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                let uuid = Uuid::parse_str(text).map_err(|error| DomainError::InvalidId {
                    entity: $entity,
                    value: text.to_owned(),
                    reason: error.to_string(),
                })?;
                Self::from_uuid(uuid)
            }
        }

        impl TryFrom<Uuid> for $name {
            type Error = DomainError;

            fn try_from(uuid: Uuid) -> Result<Self, Self::Error> {
                Self::from_uuid(uuid)
            }
        }

        impl From<$name> for Uuid {
            fn from(id: $name) -> Uuid {
                id.0
            }
        }
    };
}

define_id!(OrgId, "org");
define_id!(AgentId, "agent");
define_id!(AdminTokenId, "admin token");
define_id!(DepartmentId, "department");
define_id!(DepartmentInviteId, "department invite");
define_id!(ProductCategoryId, "product category");
define_id!(ProductId, "product");
define_id!(CartId, "cart");
define_id!(KnowledgeGroupId, "knowledge group");
define_id!(KnowledgeItemId, "knowledge item");
define_id!(FileId, "file");
define_id!(IntegrationId, "integration");
define_id!(ConversationId, "conversation");
define_id!(MessageId, "message");
define_id!(AttachmentId, "attachment");
define_id!(TurnId, "turn");
define_id!(AssistantThreadId, "assistant thread");
define_id!(AssistantTrayItemId, "assistant tray item");
define_id!(OutboxId, "outbox item");
define_id!(InboxId, "inbox item");
define_id!(AuditId, "audit record");
define_id!(RecordId, "case");
define_id!(FlowId, "flow");
define_id!(RevisionId, "flow revision");
define_id!(ExecutionId, "flow execution");
define_id!(RecordEventId, "case event");
define_id!(EffectId, "flow effect");
define_id!(PushSubscriptionId, "push subscription");

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Duration;

    use serde::de::IntoDeserializer;
    use serde::de::value::{Error as ValueError, StrDeserializer};

    use super::*;

    #[test]
    fn generate_produces_uuid_v7() {
        let id = AgentId::generate();
        assert_eq!(id.as_uuid().get_version_num(), 7);
        assert_eq!(id.as_uuid().get_variant(), uuid::Variant::RFC4122);
    }

    #[test]
    fn later_ids_order_later_by_time() {
        let before = OrgId::generate();
        thread::sleep(Duration::from_millis(3));
        let after = OrgId::generate();

        assert!(before < after, "Ord must follow creation order");
        assert!(
            before.to_string() < after.to_string(),
            "the textual form also sorts by time"
        );
        let t_before = before
            .as_uuid()
            .get_timestamp()
            .expect("v7 has a timestamp");
        let t_after = after.as_uuid().get_timestamp().expect("v7 has a timestamp");
        assert!(t_before.to_unix() <= t_after.to_unix());
    }

    #[test]
    fn from_str_accepts_v7_and_round_trips() {
        let id = ConversationId::generate();
        let text = id.to_string();
        let read_back: ConversationId = text.parse().expect("valid UUID v7");
        assert_eq!(read_back, id);
    }

    const UUID_V4: &str = "f47ac10b-58cc-4372-a567-0e02b2c3d479";

    #[test]
    fn from_str_rejects_non_v7_uuid_with_context() {
        let v4 = UUID_V4.to_owned();
        let error = v4.parse::<MessageId>().expect_err("v4 must be refused");

        match &error {
            DomainError::InvalidId {
                entity,
                value,
                reason,
            } => {
                assert_eq!(entity.to_string(), "message");
                assert_eq!(value, &v4);
                assert!(reason.contains("expected UUID v7"), "reason: {reason}");
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn from_str_rejects_text_that_is_not_uuid() {
        assert!("not-a-uuid".parse::<OrgId>().is_err());
    }

    #[test]
    fn deserialize_rejects_non_v7_uuid() {
        let inbound: StrDeserializer<'_, ValueError> = UUID_V4.into_deserializer();
        assert!(AgentId::deserialize(inbound).is_err());

        let v7 = AgentId::generate().to_string();
        let inbound: StrDeserializer<'_, ValueError> = v7.as_str().into_deserializer();
        assert!(AgentId::deserialize(inbound).is_ok());
    }

    #[test]
    fn domain_error_carries_entity_and_id() {
        let error = DomainError::NotFound {
            entity: "agent",
            id: "0190-abc".to_owned(),
        };
        let text = error.to_string();
        assert!(text.contains("agent"), "message: {text}");
        assert!(text.contains("0190-abc"), "message: {text}");

        let conflict = DomainError::VersionConflict {
            entity: "product",
            id: "x".to_owned(),
            expected: 2,
            current: 3,
        };
        let text = conflict.to_string();
        assert!(
            text.contains("expected 2") && text.contains("current 3"),
            "message: {text}"
        );
    }
}
