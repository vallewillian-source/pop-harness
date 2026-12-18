use thiserror::Error;

pub type DomainResult<T> = Result<T, DomainError>;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum DomainError {
    #[error("invalid {entity} id ({value}): {reason}")]
    InvalidId {
        entity: &'static str,
        value: String,
        reason: String,
    },

    #[error("{entity} {id} not found")]
    NotFound { entity: &'static str, id: String },

    #[error("version conflict in {entity} {id}: expected {expected}, current {current}")]
    VersionConflict {
        entity: &'static str,
        id: String,
        expected: u64,
        current: u64,
    },

    #[error("invalid field {field}: {reason}")]
    Validation { field: &'static str, reason: String },

    #[error("{entity} {id} cannot be deleted: {reason}")]
    Conflict {
        entity: &'static str,
        id: String,
        reason: String,
    },

    #[error(
        "reserved slug `{slug}` is already taken by a regular agent; rename or delete it first"
    )]
    ReservedSlugTaken { slug: String },

    #[error("agent {id} is {status}: it does not open a new turn")]
    AgentInactive { id: String, status: String },

    #[error(
        "a channel without an assistant needs a department when the organization has active departments"
    )]
    DepartmentRequired,

    #[error("case {id} is closed: a new message opens another case")]
    RecordClosed { id: String },

    #[error("case {case_id} already has execution {execution_id} active")]
    ExecutionAlreadyActive {
        case_id: String,
        execution_id: String,
    },

    #[error("flow {flow_id} is not granted to agent {agent_id}")]
    FlowNotAllowed { flow_id: String, agent_id: String },

    #[error("action `{action}` refused: {reason}")]
    InvalidAction { action: String, reason: String },

    #[error("fields refused in case {case_id}: {}", .errors.join("; "))]
    InvalidFields {
        case_id: String,
        errors: Vec<String>,
    },

    #[error("fields refused in step {step}: {}", .errors.join("; "))]
    InvalidStepFields { step: String, errors: Vec<String> },

    #[error("conversation {id} is closed: the customer's next message opens another one")]
    ConversationClosed { id: String },

    #[error("conversation {id} has no assistant: it stays in the department queue")]
    ConversationWithoutAssistant { id: String },

    #[error("the stored structure of flow {flow} does not match the text: {reason}")]
    IrDivergent { flow: String, reason: String },

    #[error("invalid rule: {reason}")]
    InvalidRule { reason: String },

    #[error("rule limit exceeded: {reason}")]
    RuleLimit { reason: String },

    #[error(
        "agent {agent_id}: {requested} granted flows exceed the limit of {limit}; revoke one first"
    )]
    FlowLimitPerAgent {
        agent_id: String,
        limit: u32,
        requested: u32,
    },
}

impl DomainError {
    pub fn api_code(&self) -> &'static str {
        match self {
            DomainError::InvalidId { .. } => "invalid_id",
            DomainError::NotFound { .. } => "not_found",
            DomainError::VersionConflict { .. } => "version_conflict",
            DomainError::Validation { .. } => "validation_error",
            DomainError::Conflict { .. } => "conflict",
            DomainError::ReservedSlugTaken { .. } => "reserved_slug_taken",
            DomainError::AgentInactive { .. } => "conflict",
            DomainError::DepartmentRequired => "department_required",
            DomainError::RecordClosed { .. } => "case_closed",
            DomainError::ExecutionAlreadyActive { .. } => "execution_active",
            DomainError::FlowNotAllowed { .. } => "flow_not_allowed",
            DomainError::InvalidAction { .. } => "invalid_action",
            DomainError::InvalidFields { .. } => "invalid_fields",
            DomainError::InvalidStepFields { .. } => "invalid_fields",
            DomainError::ConversationClosed { .. } => "conversation_closed",
            DomainError::ConversationWithoutAssistant { .. } => "conversation_without_assistant",
            DomainError::IrDivergent { .. } => "ir_divergent",
            DomainError::FlowLimitPerAgent { .. } => "max_flows_per_agent",
            DomainError::InvalidRule { .. } => "invalid_rule",
            DomainError::RuleLimit { .. } => "rule_limit",
        }
    }

    pub fn http_status(&self) -> u16 {
        match self {
            DomainError::InvalidId { .. } | DomainError::Validation { .. } => 400,
            DomainError::NotFound { .. } => 404,
            DomainError::FlowNotAllowed { .. } => 403,
            DomainError::VersionConflict { .. } => 412,
            DomainError::Conflict { .. }
            | DomainError::ReservedSlugTaken { .. }
            | DomainError::AgentInactive { .. }
            | DomainError::RecordClosed { .. }
            | DomainError::ExecutionAlreadyActive { .. }
            | DomainError::InvalidAction { .. }
            | DomainError::ConversationClosed { .. }
            | DomainError::ConversationWithoutAssistant { .. }
            | DomainError::IrDivergent { .. }
            | DomainError::FlowLimitPerAgent { .. } => 409,
            DomainError::InvalidFields { .. } | DomainError::InvalidStepFields { .. } => 400,
            DomainError::InvalidRule { .. } | DomainError::RuleLimit { .. } => 400,
            DomainError::DepartmentRequired => 422,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module_errors() -> Vec<(DomainError, &'static str, u16)> {
        vec![
            (
                DomainError::RecordClosed {
                    id: "case-1".to_owned(),
                },
                "case_closed",
                409,
            ),
            (
                DomainError::ExecutionAlreadyActive {
                    case_id: "case-1".to_owned(),
                    execution_id: "exec-1".to_owned(),
                },
                "execution_active",
                409,
            ),
            (
                DomainError::FlowNotAllowed {
                    flow_id: "flow-1".to_owned(),
                    agent_id: "agent-1".to_owned(),
                },
                "flow_not_allowed",
                403,
            ),
            (
                DomainError::InvalidAction {
                    action: "confirm".to_owned(),
                    reason: "only with `period` filled in".to_owned(),
                },
                "invalid_action",
                409,
            ),
            (
                DomainError::InvalidFields {
                    case_id: "case-1".to_owned(),
                    errors: vec!["period: option `afternoon` does not exist".to_owned()],
                },
                "invalid_fields",
                400,
            ),
            (
                DomainError::ConversationClosed {
                    id: "conversation-1".to_owned(),
                },
                "conversation_closed",
                409,
            ),
            (
                DomainError::ConversationWithoutAssistant {
                    id: "conversation-1".to_owned(),
                },
                "conversation_without_assistant",
                409,
            ),
            (
                DomainError::ReservedSlugTaken {
                    slug: "no-assistant".to_owned(),
                },
                "reserved_slug_taken",
                409,
            ),
            (
                DomainError::FlowLimitPerAgent {
                    agent_id: "agent-1".to_owned(),
                    limit: 20,
                    requested: 21,
                },
                "max_flows_per_agent",
                409,
            ),
            (
                DomainError::IrDivergent {
                    flow: "schedule_visit".to_owned(),
                    reason: "the steps differ from recompiling the text".to_owned(),
                },
                "ir_divergent",
                409,
            ),
            (
                DomainError::InvalidRule {
                    reason: "the `problema_grave` function returned something that is not `True`/`False`"
                        .to_owned(),
                },
                "invalid_rule",
                400,
            ),
            (
                DomainError::RuleLimit {
                    reason: "the `problema_grave` function went past the 200 ms deadline".to_owned(),
                },
                "rule_limit",
                400,
            ),
            (DomainError::DepartmentRequired, "department_required", 422),
        ]
    }

    #[test]
    fn module_errors_have_api_code_and_status() {
        for (error, code, status) in module_errors() {
            assert_eq!(error.api_code(), code, "code of {error:?}");
            assert_eq!(error.http_status(), status, "status of {error:?}");
        }
    }

    #[test]
    fn engine_rejected_fields_share_record_code() {
        let error = DomainError::InvalidStepFields {
            step: "collection".to_owned(),
            errors: vec!["period: expected one of the options: `morning`, `afternoon`".to_owned()],
        };
        assert_eq!(error.api_code(), "invalid_fields");
        assert_eq!(error.http_status(), 400);
        assert!(
            error.to_string().contains("collection"),
            "the message has to name the step: {error}"
        );
    }

    #[test]
    fn new_error_api_codes_are_distinct() {
        let mut codes: Vec<&str> = module_errors()
            .iter()
            .map(|(error, _, _)| error.api_code())
            .collect();
        let total = codes.len();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), total, "two new errors with the same API code");
    }

    #[test]
    fn old_codes_follow_api_docs() {
        let cases = [
            (
                DomainError::InvalidId {
                    entity: "agent",
                    value: "x".to_owned(),
                    reason: "not a UUID".to_owned(),
                },
                "invalid_id",
                400,
            ),
            (
                DomainError::NotFound {
                    entity: "agent",
                    id: "x".to_owned(),
                },
                "not_found",
                404,
            ),
            (
                DomainError::VersionConflict {
                    entity: "product",
                    id: "x".to_owned(),
                    expected: 1,
                    current: 2,
                },
                "version_conflict",
                412,
            ),
            (
                DomainError::Validation {
                    field: "slug",
                    reason: "empty".to_owned(),
                },
                "validation_error",
                400,
            ),
            (
                DomainError::Conflict {
                    entity: "category",
                    id: "x".to_owned(),
                    reason: "it has products".to_owned(),
                },
                "conflict",
                409,
            ),
            (
                DomainError::AgentInactive {
                    id: "x".to_owned(),
                    status: "paused".to_owned(),
                },
                "conflict",
                409,
            ),
        ];
        for (error, code, status) in cases {
            assert_eq!(error.api_code(), code, "code of {error:?}");
            assert_eq!(error.http_status(), status, "status of {error:?}");
        }
    }

    #[test]
    fn invalid_fields_lists_every_error() {
        let error = DomainError::InvalidFields {
            case_id: "case-1".to_owned(),
            errors: vec![
                "period: option `afternoon` does not exist".to_owned(),
                "postal_code: required".to_owned(),
            ],
        };
        let text = error.to_string();
        assert!(text.contains("case-1"), "message: {text}");
        assert!(text.contains("period"), "message: {text}");
        assert!(text.contains("postal_code"), "message: {text}");
        assert!(text.contains("; "), "message without separator: {text}");
    }

    #[test]
    fn flow_not_allowed_names_flow_and_agent() {
        let error = DomainError::FlowNotAllowed {
            flow_id: "flow-9".to_owned(),
            agent_id: "agent-3".to_owned(),
        };
        let text = error.to_string();
        assert!(text.contains("flow-9"), "message: {text}");
        assert!(text.contains("agent-3"), "message: {text}");
    }

    #[test]
    fn reserved_slug_taken_names_the_slug_and_answers_409() {
        let error = DomainError::ReservedSlugTaken {
            slug: "no-assistant".to_owned(),
        };
        assert_eq!(error.api_code(), "reserved_slug_taken");
        assert_eq!(error.http_status(), 409);
        assert!(
            error.to_string().contains("no-assistant"),
            "message: {error}"
        );
    }
}
