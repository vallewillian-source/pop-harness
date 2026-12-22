use crate::local::paths::ServerPlatform;
use crate::local::platform;
use std::path::{Path, PathBuf};

pub const FALLBACK_DOWNLOAD_NAME: &str = "download";
pub const DOWNLOADS_DIR_NAME: &str = "Downloads";

pub fn parse_user_dirs_download(text: &str, home: &Path) -> Option<PathBuf> {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(rest) = line.strip_prefix("XDG_DOWNLOAD_DIR=") else {
            continue;
        };
        let value = rest.trim().trim_matches('"');
        if value.is_empty() {
            continue;
        }
        let expanded = expand_home(value, home);
        return Some(absolute_download_dir(&expanded, home));
    }
    None
}

pub fn expand_home(value: &str, home: &Path) -> PathBuf {
    if value == "$HOME" {
        return home.to_path_buf();
    }
    if let Some(rest) = value.strip_prefix("$HOME/") {
        return home.join(rest);
    }
    PathBuf::from(value)
}

pub fn absolute_download_dir(value: &Path, home: &Path) -> PathBuf {
    if value.is_absolute() {
        value.to_path_buf()
    } else {
        home.join(value)
    }
}

pub fn resolve_download_dir_from(
    env_download: Option<&str>,
    user_dirs_text: Option<&str>,
    home: Option<&Path>,
) -> PathBuf {
    let home = home
        .map(|value| value.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("~"));
    if let Some(value) = env_download
        && !value.trim().is_empty()
    {
        let expanded = expand_home(value.trim(), &home);
        return absolute_download_dir(&expanded, &home);
    }
    if let Some(text) = user_dirs_text
        && let Some(dir) = parse_user_dirs_download(text, &home)
    {
        return dir;
    }
    home.join(DOWNLOADS_DIR_NAME)
}

pub fn resolve_download_dir_for(
    platform: ServerPlatform,
    env_download: Option<&str>,
    user_dirs_text: Option<&str>,
    home: Option<&Path>,
    known_folder: Option<&Path>,
) -> PathBuf {
    match platform {
        ServerPlatform::Linux => resolve_download_dir_from(env_download, user_dirs_text, home),
        ServerPlatform::Macos => {
            let home = home
                .map(|value| value.to_path_buf())
                .unwrap_or_else(|| PathBuf::from("~"));
            home.join(DOWNLOADS_DIR_NAME)
        }
        ServerPlatform::Windows => {
            if let Some(known) = known_folder {
                return known.to_path_buf();
            }
            let home = home
                .map(|value| value.to_path_buf())
                .unwrap_or_else(|| PathBuf::from("~"));
            home.join(DOWNLOADS_DIR_NAME)
        }
    }
}

pub fn resolve_download_dir() -> PathBuf {
    let platform = ServerPlatform::current();
    if platform != ServerPlatform::Linux {
        let env_lookup = |name: &str| std::env::var(name).ok();
        let home = platform::home_dir_for(platform, &env_lookup).map(PathBuf::from);
        let known = dirs::download_dir();
        return resolve_download_dir_for(platform, None, None, home.as_deref(), known.as_deref());
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let env_download = std::env::var("XDG_DOWNLOAD_DIR").ok();
    let user_dirs_text = home.as_ref().and_then(|home_dir| {
        let config_home = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir.join(".config"));
        std::fs::read_to_string(config_home.join("user-dirs.dirs")).ok()
    });
    resolve_download_dir_from(
        env_download.as_deref(),
        user_dirs_text.as_deref(),
        home.as_deref(),
    )
}

pub fn sanitize_file_name(name: &str) -> Option<String> {
    let file_name = Path::new(name)
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| name.to_string());
    let cleaned: String = file_name
        .chars()
        .map(|character| {
            if character == '/' || character == '\\' || character == '\0' {
                '_'
            } else {
                character
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        None
    } else {
        Some(trimmed.to_string())
    }
}

pub fn percent_decode(segment: &str) -> String {
    let bytes = segment.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[index + 1..index + 3])
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            out.push(byte);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn split_stem_extension(name: &str) -> (String, String) {
    match name.rfind('.') {
        Some(0) | None => (name.to_string(), String::new()),
        Some(index) => (name[..index].to_string(), name[index..].to_string()),
    }
}

pub fn unique_download_path(dir: &Path, file_name: &str) -> PathBuf {
    let (stem, extension) = split_stem_extension(file_name);
    let mut candidate = dir.join(file_name);
    for counter in 0..1000_u32 {
        if counter > 0 {
            candidate = dir.join(format!("{stem} ({counter}){extension}"));
        }
        if !candidate.exists() {
            return candidate;
        }
    }
    candidate
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedNotice {
    pub title: String,
    pub folder: PathBuf,
}

pub fn saved_notice_for(path: &Path) -> SavedNotice {
    let file_name = path
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| FALLBACK_DOWNLOAD_NAME.to_string());
    let folder = path
        .parent()
        .filter(|value| !value.as_os_str().is_empty())
        .map(|value| value.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    SavedNotice {
        title: format!("Saved {file_name}"),
        folder,
    }
}
