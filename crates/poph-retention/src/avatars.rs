use std::collections::HashSet;
use std::fs;
use std::path::Path;

use poph_store::{AvatarSweepCounts, Store};
use poph_types::OrgId;

use crate::blobs::{find_orphans, remove};
use crate::error::RetentionError;

pub const AVATAR_ORPHAN_GRACE_MS: i64 = 3_600_000;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AvatarSweepReport {
    pub simulation: bool,
    pub entries: AvatarSweepCounts,
    pub folders_checked: u64,
    pub orphan_files: u64,
    pub deleted_files: u64,
}

pub fn sweep(
    store: &Store,
    folder: &Path,
    simulate: bool,
) -> Result<AvatarSweepReport, RetentionError> {
    let now = store.now();
    let entries = store
        .avatars()
        .sweep_entries(!simulate)
        .map_err(|error| RetentionError::Database(error.to_string()))?;
    let mut report = AvatarSweepReport {
        simulation: simulate,
        entries,
        ..AvatarSweepReport::default()
    };
    let directories = match fs::read_dir(folder) {
        Ok(directories) => directories,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(report),
        Err(error) => return Err(file_error(folder, error)),
    };
    let mut org_folders = Vec::new();
    for entry in directories {
        let entry = entry.map_err(|error| file_error(folder, error))?;
        let file_type = entry
            .file_type()
            .map_err(|error| file_error(&entry.path(), error))?;
        if !file_type.is_dir() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Ok(org_id) = name.parse::<OrgId>() else {
            continue;
        };
        org_folders.push((org_id, entry.path()));
    }
    org_folders.sort_by_key(|entry| entry.0);
    let cutoff = now.saturating_sub(AVATAR_ORPHAN_GRACE_MS);
    for (org_id, path) in org_folders {
        report.folders_checked += 1;
        let referenced: HashSet<String> = store
            .avatars()
            .referenced_hashes_after_sweep(org_id)
            .map_err(|error| RetentionError::Database(error.to_string()))?
            .into_iter()
            .collect();
        let orphans = find_orphans(&path, &referenced, cutoff)?;
        report.orphan_files += orphans.len() as u64;
        if !simulate {
            for orphan in &orphans {
                remove(orphan)?;
                report.deleted_files += 1;
            }
        }
    }
    Ok(report)
}

fn file_error(path: &Path, error: std::io::Error) -> RetentionError {
    RetentionError::Files {
        path: path.display().to_string(),
        reason: error.to_string(),
    }
}
