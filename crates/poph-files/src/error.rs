use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Error)]
#[non_exhaustive]
pub enum FileError {
    #[error("the file is empty")]
    Empty,

    #[error("the file has {size_mb} MB and the limit is {limit_mb} MB; it was not written")]
    Large { size_mb: f64, limit_mb: f64 },

    #[error("file refused: {0}")]
    UnsupportedType(String),

    #[error("file refused: the name ends in .{declared}, but the content is {real}")]
    MisleadingExtension { declared: String, real: String },

    #[error("could not read the file: {0}")]
    Reading(String),

    #[error("reading the file took longer than {limit_seconds} s and was interrupted")]
    Time { limit_seconds: f64 },

    #[error("file reading program unavailable: {0}")]
    Extractor(String),

    #[error("failed to write the file to disk: {0}")]
    WriteOutcome(String),

    #[error("invalid file configuration: {0}")]
    Configuration(String),
}
