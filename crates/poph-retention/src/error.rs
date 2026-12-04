#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RetentionError {
    #[error("invalid retention for org {org}: {reason}. Nothing was deleted in that org.")]
    InvalidConfig { org: String, reason: String },
    #[error("there is no org with the id {0}. Nothing was deleted.")]
    OrgNotFound(String),
    #[error("database failure: {0}")]
    Database(String),
    #[error("file failure at {path}: {reason}")]
    Files { path: String, reason: String },
}
