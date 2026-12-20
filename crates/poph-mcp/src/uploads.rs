use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use thiserror::Error;

use crate::executor::MultipartPart;

const MAX_FILENAME_BYTES: usize = 255;

const ALLOWED_CONTENT_TYPES: &[&str] = &[
    "application/json",
    "application/msword",
    "application/pdf",
    "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    "image/gif",
    "image/jpeg",
    "image/png",
    "image/webp",
    "text/csv",
    "text/markdown",
    "text/plain",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UploadLimits {
    pub max_bytes: usize,
}

impl Default for UploadLimits {
    fn default() -> Self {
        Self {
            max_bytes: 10 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadInput {
    pub base64: String,
    pub filename: Option<String>,
    pub content_type: Option<String>,
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum UploadError {
    #[error("invalid base64 content: {0}")]
    InvalidBase64(String),
    #[error("upload exceeds the maximum of {max} bytes")]
    TooLarge { size: usize, max: usize },
    #[error("upload is empty")]
    Empty,
    #[error("upload filename is required")]
    MissingFilename,
    #[error("invalid upload filename: {0}")]
    InvalidFilename(String),
    #[error("upload content type is required")]
    MissingContentType,
    #[error("upload content type `{0}` is not allowed")]
    UnsupportedContentType(String),
}

fn validate_filename(filename: &str) -> Result<(), UploadError> {
    if filename.is_empty() {
        return Err(UploadError::MissingFilename);
    }
    if filename.len() > MAX_FILENAME_BYTES {
        return Err(UploadError::InvalidFilename(
            "filename is too long".to_string(),
        ));
    }
    if filename == "." || filename == ".." {
        return Err(UploadError::InvalidFilename(
            "filename cannot be a dot segment".to_string(),
        ));
    }
    if filename
        .chars()
        .any(|character| character.is_control() || matches!(character, '/' | '\\'))
    {
        return Err(UploadError::InvalidFilename(
            "filename cannot contain path separators or control characters".to_string(),
        ));
    }
    Ok(())
}

fn normalize_content_type(raw: &str) -> String {
    raw.split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

fn validate_content_type(content_type: &str) -> Result<String, UploadError> {
    let normalized = normalize_content_type(content_type);
    if normalized.is_empty() {
        return Err(UploadError::MissingContentType);
    }
    let valid_syntax = normalized
        .split_once('/')
        .is_some_and(|(kind, subtype)| !kind.is_empty() && !subtype.is_empty());
    if !valid_syntax {
        return Err(UploadError::UnsupportedContentType(normalized));
    }
    if !ALLOWED_CONTENT_TYPES.contains(&normalized.as_str()) {
        return Err(UploadError::UnsupportedContentType(normalized));
    }
    Ok(normalized)
}

pub fn is_allowed_content_type(content_type: &str) -> bool {
    validate_content_type(content_type).is_ok()
}

pub fn decode_upload(
    part_name: &str,
    input: &UploadInput,
    limits: &UploadLimits,
) -> Result<MultipartPart, UploadError> {
    let filename = input
        .filename
        .as_deref()
        .ok_or(UploadError::MissingFilename)?;
    validate_filename(filename)?;
    let content_type = input
        .content_type
        .as_deref()
        .ok_or(UploadError::MissingContentType)?;
    let content_type = validate_content_type(content_type)?;
    if input.base64.trim().is_empty() {
        return Err(UploadError::Empty);
    }
    let max_encoded = limits.max_bytes.div_ceil(3).saturating_mul(4);
    if input.base64.len() > max_encoded.saturating_add(4) {
        return Err(UploadError::TooLarge {
            size: input.base64.len(),
            max: limits.max_bytes,
        });
    }
    let data = STANDARD
        .decode(input.base64.as_bytes())
        .map_err(|error| UploadError::InvalidBase64(error.to_string()))?;
    if data.len() > limits.max_bytes {
        return Err(UploadError::TooLarge {
            size: data.len(),
            max: limits.max_bytes,
        });
    }
    if data.is_empty() {
        return Err(UploadError::Empty);
    }
    Ok(MultipartPart {
        name: part_name.to_string(),
        filename: Some(filename.to_string()),
        content_type: Some(content_type),
        data,
    })
}
