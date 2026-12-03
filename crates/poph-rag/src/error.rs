use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum RagError {
    #[error("embedding model not installed ({file}); run `poph model install`")]
    ModelMissing { file: String },

    #[error(
        "the model file {file} does not match the expected sha256 (expected {expected}, got {actual}); run `poph model install` again"
    )]
    ChecksumMismatch {
        file: String,
        expected: String,
        actual: String,
    },

    #[error("could not load the embedding model: {0}")]
    Loading(String),

    #[error("failed to generate the embedding: {0}")]
    Inference(String),

    #[error("the embedding queue was closed before answering")]
    QueueClosed,

    #[error("invalid embedding configuration: {0}")]
    Configuration(String),

    #[error("failed to download {file}: {reason}")]
    Download { file: String, reason: String },

    #[error("file failure in the models folder: {0}")]
    File(String),

    #[error("search index failure (rag.db): {0}")]
    Database(String),

    #[error("invalid knowledge item: {0}")]
    Item(String),
}
