use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum LlmError {
    #[error("invalid LLM configuration: {0}")]
    Configuracao(String),

    #[error("LLM request refused before sending: {0}")]
    InvalidRequest(String),

    #[error("the provider refused the request (HTTP {status}): {mensagem}")]
    Rejected { status: u16, mensagem: String },

    #[error("provider unavailable after {tentativas} attempt(s): {last_error}")]
    Unavailable { tentativas: u32, last_error: String },

    #[error("TLS failure while talking to the provider: {0}")]
    Tls(String),

    #[error("the provider call went past {seconds} s")]
    TimedOut { seconds: u64 },

    #[error("the connection to the provider dropped during the response: {0}")]
    ConnectionInterrupted(String),

    #[error("provider response outside the expected format: {0}")]
    InvalidResponse(String),

    #[error("the provider returned an error during the response: {0}")]
    StreamError(String),

    #[error("LLM call cancelled")]
    Cancelled,
}

impl LlmError {
    pub fn is_transient(&self) -> bool {
        matches!(self, LlmError::Unavailable { .. })
    }
}
