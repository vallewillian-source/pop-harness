use poph_types::DomainError;
use thiserror::Error;

pub type TransitionOutcome<T> = Result<T, AgentError>;

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum AgentError {
    #[error(transparent)]
    Domain(#[from] DomainError),

    #[error(transparent)]
    Store(#[from] poph_store::StoreError),

    #[error(
        "conversation queue full ({capacidade} events): the event was not accepted; resend it later"
    )]
    QueueCheia { capacidade: usize },

    #[error("the conversation actor was closed before receiving the event")]
    ActorClosed,

    #[error("no {scope} slot within {wait_ms} ms: the instance is busy")]
    WithoutSlot { scope: String, wait_ms: u64 },

    #[error("no slot for a provider call to `{provider}` within {wait_ms} ms")]
    WithoutSlotProvider { provider: String, wait_ms: u64 },

    #[error("org quota of {limit} messages per minute exhausted: try again in {wait_ms} ms")]
    CotaExhausted { limit: u32, wait_ms: u64 },

    #[error("invalid input event: {reason}")]
    EventInvalid { reason: String },

    #[error("knowledge base search: {0}")]
    Rag(#[from] poph_rag::RagError),

    #[error("internal hot state error: {0}")]
    Internal(String),
}

impl AgentError {
    pub fn eh_transient(&self) -> bool {
        matches!(
            self,
            AgentError::QueueCheia { .. }
                | AgentError::WithoutSlot { .. }
                | AgentError::WithoutSlotProvider { .. }
                | AgentError::CotaExhausted { .. }
        )
    }
}
