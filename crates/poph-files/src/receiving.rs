use std::path::PathBuf;

use poph_types::OrgId;

use crate::blob;
use crate::config::FileConfig;
use crate::envelope::{UNTRUSTED_NOTICE, envelopar};
use crate::error::FileError;
use crate::extraction;
use crate::file_type::{Kind, classify};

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
    let content = if kind.is_image() {
        Content::Image {
            mime: kind.mime().to_owned(),
            bytes: bytes.to_vec(),
        }
    } else if size > extraction::MAX_EXTRACTION_INPUT_BYTES {
        Content::Skipped
    } else {
        let format = kind
            .reader_format()
            .ok_or_else(|| FileError::Reading("format without a reader".to_owned()))?;
        let extracted = extraction::extrair(config, format, bytes)?;
        if extracted.characters == 0 {
            Content::NoText
        } else {
            Content::Text {
                envelopado: envelopar(&extracted.text),
                original_characters: extracted.characters,
                truncated: extracted.characters > config.character_limit,
            }
        }
    };

    let stored = blob::write(&config.blob_folder, org, bytes)?;
    Ok(ReceivedFile {
        metadata: FileMetadata {
            original_name: display_name(name),
            size_bytes: size,
            sha256: stored.sha256,
            mime_real: kind.mime().to_owned(),
            kind,
            blob_path: stored.path,
            blob_already_existed: stored.already_existed,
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
