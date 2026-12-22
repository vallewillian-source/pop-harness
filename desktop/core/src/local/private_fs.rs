use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub const PRIVATE_DIR_MODE: u32 = 0o700;
pub const PRIVATE_FILE_MODE: u32 = 0o600;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn non_empty_trimmed(value: Option<String>) -> Option<String> {
    let raw = value?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn join_windows(parts: &[&str]) -> String {
    let mut joined = String::new();
    for part in parts {
        if part.is_empty() {
            continue;
        }
        if joined.is_empty() {
            joined.push_str(part);
        } else {
            if !joined.ends_with('\\') && !joined.ends_with('/') {
                joined.push('\\');
            }
            joined.push_str(part.trim_start_matches(['\\', '/']));
        }
    }
    joined
}

pub fn windows_per_user_dir(
    roaming: bool,
    lookup: &dyn Fn(&str) -> Option<String>,
) -> Option<String> {
    let direct = if roaming {
        lookup("APPDATA")
    } else {
        lookup("LOCALAPPDATA")
    };
    if let Some(value) = non_empty_trimmed(direct) {
        return Some(value);
    }
    let profile = non_empty_trimmed(lookup("USERPROFILE")).or_else(|| {
        let drive = non_empty_trimmed(lookup("HOMEDRIVE"))?;
        let path = non_empty_trimmed(lookup("HOMEPATH"))?;
        Some(join_windows(&[&drive, &path]))
    })?;
    Some(join_windows(&[
        &profile,
        "AppData",
        if roaming { "Roaming" } else { "Local" },
    ]))
}

pub fn set_file_mode(path: &Path, mode: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
        Ok(())
    }
}

pub fn ensure_private_dir(path: &Path, mode: u32) -> io::Result<()> {
    if path.as_os_str().is_empty() {
        return Ok(());
    }
    if !path.exists() {
        let mut builder = DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(mode);
        }
        builder.create(path)?;
    }
    set_file_mode(path, mode)
}

pub fn open_private_new(path: &Path, mode: u32) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(mode);
    }
    let file = options.open(path)?;
    set_file_mode(path, mode)?;
    Ok(file)
}

pub fn open_private_append(path: &Path, mode: u32) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(mode);
    }
    let file = options.open(path)?;
    set_file_mode(path, mode)?;
    Ok(file)
}

pub fn write_file_with_mode(path: &Path, content: &[u8], mode: u32) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(mode);
    }
    let mut file = options.open(path)?;
    file.write_all(content)?;
    file.sync_all()?;
    drop(file);
    set_file_mode(path, mode)
}

pub fn temporary_path(path: &Path) -> PathBuf {
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "tmp".to_string());
    parent.join(format!(
        ".{name}.tmp-{}-{}-{counter:x}",
        std::process::id(),
        nanos
    ))
}

pub fn write_file_atomic(
    path: &Path,
    content: &[u8],
    dir_mode: u32,
    file_mode: u32,
) -> io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    ensure_private_dir(parent, dir_mode)?;
    let temporary = temporary_path(path);
    let result = (|| -> io::Result<()> {
        let mut file = open_private_new(&temporary, file_mode)?;
        file.write_all(content)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)?;
        set_file_mode(path, file_mode)?;
        if let Ok(directory) = File::open(parent) {
            let _ = directory.sync_all();
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}
