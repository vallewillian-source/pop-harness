use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::error::FileError;

pub const DEFAULT_FILE_LIMIT: u64 = 16 * 1024 * 1024;
pub const DEFAULT_TEXT_LIMIT: usize = 20_000;
pub const DEFAULT_EXTRACTION_TIME: Duration = Duration::from_secs(5);
pub const DEFAULT_EXTRACTION_MEMORY: u64 = 512 * 1024 * 1024;

const MIN_MEMORY: u64 = 128 * 1024 * 1024;
const MAX_FILE_LIMIT: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct FileConfig {
    pub blob_folder: PathBuf,
    pub byte_limit: u64,
    pub character_limit: usize,
    pub extraction_time: Duration,
    pub extraction_memory_bytes: u64,
    pub extractor_path: Option<PathBuf>,
}

impl FileConfig {
    pub fn default(blob_folder: impl AsRef<Path>) -> Self {
        Self {
            blob_folder: blob_folder.as_ref().to_path_buf(),
            byte_limit: DEFAULT_FILE_LIMIT,
            character_limit: DEFAULT_TEXT_LIMIT,
            extraction_time: DEFAULT_EXTRACTION_TIME,
            extraction_memory_bytes: DEFAULT_EXTRACTION_MEMORY,
            extractor_path: None,
        }
    }

    pub fn validate(&self) -> Result<(), FileError> {
        if self.byte_limit == 0 || self.byte_limit > MAX_FILE_LIMIT {
            return Err(FileError::Configuration(format!(
                "the file limit must be between 1 byte and {} MB",
                MAX_FILE_LIMIT / (1024 * 1024)
            )));
        }
        if self.character_limit == 0 {
            return Err(FileError::Configuration(
                "the character limit of the extracted text must be greater than zero".to_owned(),
            ));
        }
        if self.extraction_time.is_zero() {
            return Err(FileError::Configuration(
                "the maximum reading time must be greater than zero".to_owned(),
            ));
        }
        if self.extraction_memory_bytes < MIN_MEMORY {
            return Err(FileError::Configuration(format!(
                "the reader memory cap must be at least {} MB",
                MIN_MEMORY / (1024 * 1024)
            )));
        }
        Ok(())
    }

    pub fn effective_extractor_path(&self) -> Result<PathBuf, FileError> {
        if let Some(path) = &self.extractor_path {
            return Ok(path.clone());
        }
        let executavel = std::env::current_exe().map_err(|error| {
            FileError::Extractor(format!("I do not know where I am ({})", error.kind()))
        })?;
        let folder = executavel
            .parent()
            .ok_or_else(|| FileError::Extractor("the executable has no known folder".to_owned()))?;
        Ok(folder.join(format!("poph-extractor{}", std::env::consts::EXE_SUFFIX)))
    }
}
