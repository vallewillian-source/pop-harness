use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use poph_types::OrgId;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::error::FileError;

const STREAM_CHUNK: usize = 64 * 1024;
const SNIFF_LIMIT: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobWritten {
    pub sha256: String,
    pub path: PathBuf,
    pub already_existed: bool,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn write(blob_folder: &Path, org: OrgId, bytes: &[u8]) -> Result<BlobWritten, FileError> {
    let sha256 = sha256_hex(bytes);
    let org_folder = blob_folder.join(org.to_string());
    let destination = org_folder.join(&sha256);

    if let Ok(metadata) = fs::metadata(&destination)
        && metadata.is_file()
        && metadata.len() == bytes.len() as u64
    {
        return Ok(BlobWritten {
            sha256,
            path: destination,
            already_existed: true,
        });
    }

    fs::create_dir_all(&org_folder).map_err(|error| {
        FileError::WriteOutcome(format!("could not create the folder ({})", error.kind()))
    })?;

    let temporary = org_folder.join(format!(".{sha256}.{}.tmp", Uuid::now_v7().simple()));
    let result = write_and_rename(&temporary, &destination, bytes);
    if let Err(error) = result {
        let _ = fs::remove_file(&temporary);
        return Err(FileError::WriteOutcome(format!("{}", error.kind())));
    }

    Ok(BlobWritten {
        sha256,
        path: destination,
        already_existed: false,
    })
}

pub struct StagedBlob {
    pub sha256: String,
    pub size_bytes: u64,
    pub path: PathBuf,
    pub already_existed: bool,
    pub prefix: Vec<u8>,
    temporary: Option<PathBuf>,
    blob_folder: PathBuf,
    org_folder: PathBuf,
    created_blob_folder: bool,
    created_org_folder: bool,
    keep_dirs: bool,
}

impl StagedBlob {
    pub fn commit(mut self) -> Result<BlobWritten, FileError> {
        if self.already_existed {
            self.keep_dirs = true;
            return Ok(BlobWritten {
                sha256: self.sha256.clone(),
                path: self.path.clone(),
                already_existed: true,
            });
        }
        let Some(temporary) = self.temporary.take() else {
            return Err(FileError::WriteOutcome(
                "the staged file is not available".to_owned(),
            ));
        };
        let destination = self.org_folder.join(&self.sha256);
        if let Err(error) = fs::rename(&temporary, &destination) {
            let _ = fs::remove_file(&temporary);
            return Err(FileError::WriteOutcome(format!("{}", error.kind())));
        }
        self.keep_dirs = true;
        self.path = destination.clone();
        Ok(BlobWritten {
            sha256: self.sha256.clone(),
            path: destination,
            already_existed: false,
        })
    }
}

impl Drop for StagedBlob {
    fn drop(&mut self) {
        if let Some(temporary) = self.temporary.take() {
            let _ = fs::remove_file(temporary);
        }
        if !self.keep_dirs {
            if self.created_org_folder {
                let _ = fs::remove_dir(&self.org_folder);
            }
            if self.created_blob_folder {
                let _ = fs::remove_dir(&self.blob_folder);
            }
        }
    }
}

pub(crate) fn stage_reader<R: Read>(
    blob_folder: &Path,
    org: OrgId,
    byte_limit: u64,
    mut reader: R,
) -> Result<StagedBlob, FileError> {
    let blob_created = !blob_folder.is_dir();
    let org_folder = blob_folder.join(org.to_string());
    let org_created = !org_folder.is_dir();
    fs::create_dir_all(&org_folder).map_err(|error| {
        FileError::WriteOutcome(format!("could not create the folder ({})", error.kind()))
    })?;
    let temporary = org_folder.join(format!(".incoming.{}.tmp", Uuid::now_v7().simple()));
    let staged = stage_into(&temporary, &mut reader, byte_limit);
    let (sha256, size_bytes, prefix) = match staged {
        Ok(staged) => staged,
        Err(error) => {
            let _ = fs::remove_file(&temporary);
            if org_created {
                let _ = fs::remove_dir(&org_folder);
            }
            if blob_created {
                let _ = fs::remove_dir(blob_folder);
            }
            return Err(error);
        }
    };
    let destination = org_folder.join(&sha256);
    if let Ok(metadata) = fs::metadata(&destination)
        && metadata.is_file()
        && metadata.len() == size_bytes
    {
        let _ = fs::remove_file(&temporary);
        return Ok(StagedBlob {
            sha256,
            size_bytes,
            path: destination,
            already_existed: true,
            prefix,
            temporary: None,
            blob_folder: blob_folder.to_path_buf(),
            org_folder,
            created_blob_folder: blob_created,
            created_org_folder: org_created,
            keep_dirs: false,
        });
    }
    Ok(StagedBlob {
        sha256,
        size_bytes,
        path: temporary.clone(),
        already_existed: false,
        prefix,
        temporary: Some(temporary),
        blob_folder: blob_folder.to_path_buf(),
        org_folder,
        created_blob_folder: blob_created,
        created_org_folder: org_created,
        keep_dirs: false,
    })
}

fn stage_into<R: Read>(
    temporary: &Path,
    reader: &mut R,
    byte_limit: u64,
) -> Result<(String, u64, Vec<u8>), FileError> {
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(temporary)
        .map_err(|error| {
            FileError::WriteOutcome(format!(
                "could not create the temporary file ({})",
                error.kind()
            ))
        })?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; STREAM_CHUNK];
    let mut prefix = Vec::with_capacity(SNIFF_LIMIT);
    let mut total = 0u64;
    loop {
        let read = reader.read(&mut buffer).map_err(|error| {
            FileError::Reading(format!("could not read the input ({})", error.kind()))
        })?;
        if read == 0 {
            break;
        }
        total = total.saturating_add(read as u64);
        if total > byte_limit {
            return Err(FileError::Large {
                size_mb: total as f64 / (1024.0 * 1024.0),
                limit_mb: byte_limit as f64 / (1024.0 * 1024.0),
            });
        }
        if prefix.len() < SNIFF_LIMIT {
            let take = (SNIFF_LIMIT - prefix.len()).min(read);
            prefix.extend_from_slice(&buffer[..take]);
        }
        hasher.update(&buffer[..read]);
        file.write_all(&buffer[..read])
            .map_err(|error| FileError::WriteOutcome(format!("{}", error.kind())))?;
    }
    if total == 0 {
        return Err(FileError::Empty);
    }
    file.sync_all()
        .map_err(|error| FileError::WriteOutcome(format!("{}", error.kind())))?;
    drop(file);
    let digest = hasher.finalize();
    let sha256 = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok((sha256, total, prefix))
}

pub fn read(
    blob_folder: &Path,
    org: OrgId,
    sha256: &str,
    byte_limit: u64,
) -> Result<Vec<u8>, FileError> {
    if sha256.len() != 64
        || !sha256
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(FileError::Reading(
            "the hash of the stored file is invalid".to_owned(),
        ));
    }
    let path = blob_folder.join(org.to_string()).join(sha256);
    let metadata = fs::metadata(&path)
        .map_err(|_| FileError::Reading("the stored file is not on disk".to_owned()))?;
    if !metadata.is_file() {
        return Err(FileError::Reading(
            "the stored file is not on disk".to_owned(),
        ));
    }
    if metadata.len() > byte_limit {
        return Err(FileError::Reading(
            "the stored file exceeds the turn read limit".to_owned(),
        ));
    }
    fs::read(&path)
        .map_err(|error| FileError::Reading(format!("could not read the file ({})", error.kind())))
}

fn write_and_rename(temporary: &Path, destination: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = fs::File::create_new(temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(temporary, destination)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_conhecido() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn read_returns_stored_content() {
        let folder = std::env::temp_dir().join(format!("poph-blob-{}", Uuid::now_v7().simple()));
        let org = OrgId::generate();
        let stored = write(&folder, org, b"image-content").expect("write the blob");
        let loaded = read(&folder, org, &stored.sha256, 1024).expect("read the blob");
        assert_eq!(loaded, b"image-content");
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn read_refuses_non_sha256_hash() {
        let folder = std::env::temp_dir();
        let org = OrgId::generate();
        for hash in ["../../etc/passwd", "SHA-IN-UPPERCASE", "abc", ""] {
            let error = read(&folder, org, hash, 1024).expect_err("an invalid hash is refused");
            assert!(matches!(error, FileError::Reading(_)), "{hash}: {error:?}");
        }
    }

    #[test]
    fn read_refuses_missing_or_oversized_blob() {
        let folder = std::env::temp_dir().join(format!("poph-blob-{}", Uuid::now_v7().simple()));
        let org = OrgId::generate();
        let stored = write(&folder, org, b"0123456789").expect("write the blob");
        let missing = read(&folder, OrgId::generate(), &stored.sha256, 1024);
        assert!(matches!(missing, Err(FileError::Reading(_))));
        let large = read(&folder, org, &stored.sha256, 4);
        assert!(matches!(large, Err(FileError::Reading(_))));
        let _ = fs::remove_dir_all(&folder);
    }
}
