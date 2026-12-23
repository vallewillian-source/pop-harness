use poph_types::IntegrationError;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EvolutionError {
    #[error("invalid integration configuration: {0}")]
    InvalidConfiguration(String),

    #[error("Evolution answered {status}: {message}")]
    Response { status: u16, message: String },

    #[error("network failure talking to Evolution: {0}")]
    Network(String),

    #[error("media of {bytes} bytes exceeds the limit of {cap} bytes")]
    AttachmentTooLarge { bytes: u64, cap: u64 },

    #[error("media expired in Evolution: {0}")]
    AttachmentExpired(String),

    #[error("unexpected response from Evolution: {0}")]
    InvalidResponse(String),

    #[error("the Evolution response exceeded {cap} bytes")]
    ResponseTooLarge { cap: u64 },

    #[error("could not read the library `{blob}`: {reason}")]
    BlobUnreadable { blob: String, reason: String },
}

impl EvolutionError {
    pub fn is_transient(&self) -> bool {
        match self {
            EvolutionError::Network(_) => true,
            EvolutionError::Response { status, .. } => *status == 429 || *status >= 500,
            _ => false,
        }
    }

    pub fn instance_already_exists(&self) -> bool {
        match self {
            EvolutionError::Response { status, message } => {
                let text = message.to_ascii_lowercase();
                (*status == 403 || *status == 409 || *status == 422)
                    && ["already", "in use", "existe"]
                        .iter()
                        .any(|hint| text.contains(hint))
            }
            _ => false,
        }
    }

    pub fn instance_not_found(&self) -> bool {
        match self {
            EvolutionError::Response { status, message } => {
                let text = message.to_lowercase();
                *status == 404
                    && [
                        "does not exist",
                        "not found",
                        "n\u{e3}o existe",
                        "nao existe",
                    ]
                    .iter()
                    .any(|hint| text.contains(hint))
            }
            _ => false,
        }
    }

    pub fn to_integration(&self, operation: &str) -> IntegrationError {
        match self {
            EvolutionError::Network(reason) => IntegrationError::Unavailable {
                reason: format!("{operation}: {reason}"),
            },
            EvolutionError::Response { status, message } => IntegrationError::Refused {
                operation: operation.to_owned(),
                code: status.to_string(),
                message: message.clone(),
                transient: *status == 429 || *status >= 500,
            },
            EvolutionError::AttachmentTooLarge { bytes, cap } => {
                IntegrationError::MessageTooLarge {
                    bytes: usize::try_from(*bytes).unwrap_or(usize::MAX),
                    cap: usize::try_from(*cap).unwrap_or(usize::MAX),
                }
            }
            EvolutionError::AttachmentExpired(reason) => IntegrationError::Refused {
                operation: operation.to_owned(),
                code: "expired_media".to_owned(),
                message: reason.clone(),
                transient: false,
            },
            EvolutionError::InvalidConfiguration(reason)
            | EvolutionError::InvalidResponse(reason)
            | EvolutionError::BlobUnreadable { reason, .. } => IntegrationError::Refused {
                operation: operation.to_owned(),
                code: "invalid_integration_action".to_owned(),
                message: reason.clone(),
                transient: false,
            },
            EvolutionError::ResponseTooLarge { cap } => IntegrationError::Refused {
                operation: operation.to_owned(),
                code: "response_too_large".to_owned(),
                message: format!("the response exceeded {cap} bytes"),
                transient: false,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TransferError {
    #[error(transparent)]
    Evolution(#[from] EvolutionError),

    #[error("the {operation} started and timed out after {timeout_ms} ms; the outcome is unknown")]
    UnknownOutcome { operation: String, timeout_ms: u64 },

    #[error("could not complete the {operation}: {reason}")]
    Io { operation: String, reason: String },
}

impl TransferError {
    pub fn is_unknown_outcome(&self) -> bool {
        matches!(self, TransferError::UnknownOutcome { .. })
    }

    pub fn is_transient(&self) -> bool {
        match self {
            TransferError::Evolution(error) => error.is_transient(),
            TransferError::UnknownOutcome { .. } | TransferError::Io { .. } => false,
        }
    }

    pub fn to_integration(&self, operation: &str) -> IntegrationError {
        match self {
            TransferError::Evolution(error) => error.to_integration(operation),
            TransferError::UnknownOutcome {
                operation: started,
                timeout_ms,
            } => IntegrationError::Refused {
                operation: operation.to_owned(),
                code: "unknown_outcome".to_owned(),
                message: format!(
                    "the {started} started and timed out after {timeout_ms} ms; the outcome is unknown"
                ),
                transient: false,
            },
            TransferError::Io {
                operation: context,
                reason,
            } => IntegrationError::Refused {
                operation: operation.to_owned(),
                code: "attachment_io".to_owned(),
                message: format!("{context}: {reason}"),
                transient: false,
            },
        }
    }

    pub fn unknown_outcome(operation: &str, timeout: std::time::Duration) -> Self {
        TransferError::UnknownOutcome {
            operation: operation.to_owned(),
            timeout_ms: u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX),
        }
    }
}
