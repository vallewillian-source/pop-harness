use std::fs;
use std::path::Path;

use poph_types::OrgId;

use crate::blob::{self, BlobWritten};
use crate::error::FileError;

pub const AVATAR_FILE_MODE: u32 = 0o600;
pub const AVATAR_FOLDER_MODE: u32 = 0o700;

pub fn write(folder: &Path, org: OrgId, bytes: &[u8]) -> Result<BlobWritten, FileError> {
    prepare_folder(folder)?;
    let org_folder = folder.join(org.to_string());
    prepare_folder(&org_folder)?;
    let written = blob::write(folder, org, bytes)?;
    set_file_mode(&written.path)?;
    prepare_folder(&org_folder)?;
    Ok(written)
}

pub fn remove(folder: &Path, org: OrgId, sha256: &str) -> Result<bool, FileError> {
    if sha256.len() != 64
        || !sha256
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(FileError::Reading(
            "the hash of the stored avatar is invalid".to_owned(),
        ));
    }
    let path = folder.join(org.to_string()).join(sha256);
    match fs::remove_file(&path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(FileError::WriteOutcome(format!(
            "could not remove the avatar file ({})",
            error.kind()
        ))),
    }
}

#[cfg(unix)]
fn prepare_folder(path: &Path) -> Result<(), FileError> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

    let mut builder = fs::DirBuilder::new();
    builder.recursive(true).mode(AVATAR_FOLDER_MODE);
    builder.create(path).map_err(|error| {
        FileError::WriteOutcome(format!("could not create the folder ({})", error.kind()))
    })?;
    fs::set_permissions(path, fs::Permissions::from_mode(AVATAR_FOLDER_MODE)).map_err(|error| {
        FileError::WriteOutcome(format!(
            "could not set the folder permissions ({})",
            error.kind()
        ))
    })
}

#[cfg(not(unix))]
fn prepare_folder(path: &Path) -> Result<(), FileError> {
    fs::create_dir_all(path).map_err(|error| {
        FileError::WriteOutcome(format!("could not create the folder ({})", error.kind()))
    })
}

#[cfg(unix)]
fn set_file_mode(path: &Path) -> Result<(), FileError> {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(path, fs::Permissions::from_mode(AVATAR_FILE_MODE)).map_err(|error| {
        FileError::WriteOutcome(format!(
            "could not set the file permissions ({})",
            error.kind()
        ))
    })
}

#[cfg(not(unix))]
fn set_file_mode(_path: &Path) -> Result<(), FileError> {
    Ok(())
}
