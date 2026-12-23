use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use poph_types::OrgId;

use crate::blob;
use crate::config::FileConfig;
use crate::envelope::{UNTRUSTED_NOTICE, envelopar};
use crate::error::FileError;
use crate::extraction;
use crate::file_type::{Kind, MediaKind, classify, classify_inbound_prefix};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMetadata {
    pub original_name: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub mime_real: String,
    pub kind: Kind,
    pub blob_path: PathBuf,
    pub blob_already_existed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Image {
        mime: String,
        bytes: Vec<u8>,
    },
    Text {
        envelopado: String,
        original_characters: usize,
        truncated: bool,
    },
    NoText,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilePart {
    Text(String),
    Image { mime: String, bytes: Vec<u8> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceivedFile {
    pub metadata: FileMetadata,
    pub content: Content,
}

impl ReceivedFile {
    pub fn for_llm(self) -> Vec<FilePart> {
        match self.content {
            Content::Image { mime, bytes } => vec![FilePart::Image { mime, bytes }],
            Content::Text {
                envelopado,
                original_characters,
                truncated,
            } => {
                let mut parts = vec![FilePart::Text(UNTRUSTED_NOTICE.to_owned())];
                if truncated {
                    parts.push(FilePart::Text(format!(
                        "Warning: the file text had {original_characters} characters and was cut at the limit; part of it is not visible."
                    )));
                }
                parts.push(FilePart::Text(envelopado));
                parts
            }
            Content::NoText => vec![FilePart::Text(
                "I could not read the text of the sent file. It may be a scanned image, with no selectable text. Tell the customer the file could not be read and ask for another format or the typed text. Do not invent the content.".to_owned(),
            )],
            Content::Skipped => vec![FilePart::Text(
                "The file is larger than the text reader input limit, so its text was not extracted. The file was stored and is available for download; do not invent its content.".to_owned(),
            )],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredFile {
    pub original_name: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub mime_real: String,
    pub kind: MediaKind,
    pub dangerous: bool,
    pub blob_path: PathBuf,
    pub blob_already_existed: bool,
}

pub fn store<R: Read>(
    config: &FileConfig,
    org: OrgId,
    name: &str,
    source: R,
) -> Result<StoredFile, FileError> {
    store_with_kind(config, org, name, None, source)
}

pub fn store_with_kind<R: Read>(
    config: &FileConfig,
    org: OrgId,
    name: &str,
    kind_hint: Option<MediaKind>,
    source: R,
) -> Result<StoredFile, FileError> {
    config.validate()?;
    let staged = blob::stage_reader(&config.blob_folder, org, config.byte_limit, source)?;
    let mut inbound = classify_inbound_prefix(&staged.prefix, name);
    if let Some(kind) = kind_hint {
        inbound.kind = kind;
    }
    let original_name = display_name(name);
    let size_bytes = staged.size_bytes;
    let sha256 = staged.sha256.clone();
    let written = staged.commit()?;
    Ok(StoredFile {
        original_name,
        size_bytes,
        sha256,
        mime_real: inbound.mime_real,
        kind: inbound.kind,
        dangerous: inbound.dangerous,
        blob_path: written.path,
        blob_already_existed: written.already_existed,
    })
}

pub fn store_path(
    config: &FileConfig,
    org: OrgId,
    name: &str,
    path: &Path,
) -> Result<StoredFile, FileError> {
    store_path_with_kind(config, org, name, None, path)
}

pub fn store_path_with_kind(
    config: &FileConfig,
    org: OrgId,
    name: &str,
    kind_hint: Option<MediaKind>,
    path: &Path,
) -> Result<StoredFile, FileError> {
    config.validate()?;
    let metadata = fs::metadata(path).map_err(|error| {
        FileError::Reading(format!(
            "could not open the file to store ({})",
            error.kind()
        ))
    })?;
    if !metadata.is_file() {
        return Err(FileError::Reading(
            "the source path is not a file".to_owned(),
        ));
    }
    if metadata.len() > config.byte_limit {
        return Err(FileError::Large {
            size_mb: mb(metadata.len()),
            limit_mb: mb(config.byte_limit),
        });
    }
    let source = fs::File::open(path).map_err(|error| {
        FileError::Reading(format!(
            "could not open the file to store ({})",
            error.kind()
        ))
    })?;
    store_with_kind(config, org, name, kind_hint, source)
}

pub fn read(config: &FileConfig, stored: &StoredFile) -> Result<Content, FileError> {
    config.validate()?;
    if stored.dangerous {
        return Ok(Content::NoText);
    }
    match stored.kind {
        MediaKind::Image | MediaKind::Sticker => {
            let bytes = fs::read(&stored.blob_path).map_err(|error| {
                FileError::Reading(format!("could not read the stored file ({})", error.kind()))
            })?;
            Ok(Content::Image {
                mime: stored.mime_real.clone(),
                bytes,
            })
        }
        MediaKind::Audio | MediaKind::Video => Ok(Content::NoText),
        MediaKind::Document => {
            if stored.size_bytes > extraction::MAX_EXTRACTION_INPUT_BYTES {
                return Ok(Content::Skipped);
            }
            let Some(format) = reader_format(&stored.mime_real) else {
                return Ok(Content::NoText);
            };
            let bytes = fs::read(&stored.blob_path).map_err(|error| {
                FileError::Reading(format!("could not read the stored file ({})", error.kind()))
            })?;
            if bytes.len() as u64 > extraction::MAX_EXTRACTION_INPUT_BYTES {
                return Ok(Content::Skipped);
            }
            let extracted = extraction::extrair(config, format, &bytes)?;
            if extracted.characters == 0 {
                Ok(Content::NoText)
            } else {
                Ok(Content::Text {
                    envelopado: envelopar(&extracted.text),
                    original_characters: extracted.characters,
                    truncated: extracted.characters > config.character_limit,
                })
            }
        }
    }
}

fn reader_format(mime_real: &str) -> Option<&'static str> {
    match mime_real {
        "application/pdf" => Some("pdf"),
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => Some("docx"),
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => Some("xlsx"),
        "application/vnd.ms-excel" => Some("xls"),
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => Some("pptx"),
        _ => None,
    }
}

pub fn receive(
    config: &FileConfig,
    org: OrgId,
    name: &str,
    bytes: &[u8],
) -> Result<ReceivedFile, FileError> {
    config.validate()?;

    if bytes.is_empty() {
        return Err(FileError::Empty);
    }
    let size = bytes.len() as u64;
    if size > config.byte_limit {
        return Err(FileError::Large {
            size_mb: mb(size),
            limit_mb: mb(config.byte_limit),
        });
    }

    let kind = classify(bytes, name)?;
    let stored = store(config, org, name, Cursor::new(bytes))?;
    let content = read(config, &stored)?;
    Ok(ReceivedFile {
        metadata: FileMetadata {
            original_name: stored.original_name,
            size_bytes: stored.size_bytes,
            sha256: stored.sha256,
            mime_real: kind.mime().to_owned(),
            kind,
            blob_path: stored.blob_path,
            blob_already_existed: stored.blob_already_existed,
        },
        content,
    })
}

pub fn display_name(name: &str) -> String {
    let name_only = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let clean: String = name_only
        .chars()
        .filter(|c| !c.is_control())
        .take(255)
        .collect();
    let clean = clean.trim().to_owned();
    if clean.is_empty() {
        "file".to_owned()
    } else {
        clean
    }
}

fn mb(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_drops_folder_and_controls() {
        assert_eq!(display_name("../../etc/passwd"), "passwd");
        assert_eq!(display_name("C:\\docs\\contract.pdf"), "contract.pdf");
        assert_eq!(display_name("a\u{0007}b.pdf"), "ab.pdf");
        assert_eq!(display_name("   "), "file");
    }
}
