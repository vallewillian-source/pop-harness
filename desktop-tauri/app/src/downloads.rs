use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use tauri::Runtime;
use tauri::webview::DownloadEvent;

pub const FALLBACK_DOWNLOAD_NAME: &str = "download";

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
    home.join("Downloads")
}

pub fn resolve_download_dir() -> PathBuf {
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

pub fn suggested_file_name(destination: &Path, url: &tauri::Url) -> String {
    let destination_name = destination
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .and_then(|value| sanitize_file_name(&value));
    let url_name = url
        .path_segments()
        .and_then(|mut segments| segments.rfind(|value| !value.is_empty()))
        .map(percent_decode)
        .and_then(|value| sanitize_file_name(&value));
    if let Some(name) = &destination_name
        && name.rfind('.').is_some_and(|index| index > 0)
    {
        return name.clone();
    }
    if let Some(name) = url_name {
        return name;
    }
    if let Some(name) = destination_name {
        return name;
    }
    FALLBACK_DOWNLOAD_NAME.to_string()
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
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(_) => return candidate,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return candidate,
        }
    }
    candidate
}

pub fn handle_download<R: Runtime>(_webview: tauri::Webview<R>, event: DownloadEvent<'_>) -> bool {
    match event {
        DownloadEvent::Requested {
            url, destination, ..
        } => {
            let dir = resolve_download_dir();
            let _ = std::fs::create_dir_all(&dir);
            let name = suggested_file_name(destination, &url);
            *destination = unique_download_path(&dir, &name);
            true
        }
        DownloadEvent::Finished { path, success, .. } => {
            if success && let Some(path) = path {
                notify_saved(&path);
            }
            true
        }
        _ => true,
    }
}

#[cfg(target_os = "linux")]
fn notify_saved(path: &Path) {
    let file_name = path
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| FALLBACK_DOWNLOAD_NAME.to_string());
    let folder = path
        .parent()
        .map(|value| value.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    std::thread::spawn(move || {
        let shown = notify_rust::Notification::new()
            .summary(&format!("Saved {file_name}"))
            .action("default", "Open folder")
            .show();
        let Ok(handle) = shown else {
            return;
        };
        handle.wait_for_action(|action| {
            if action == "default" {
                open_folder(&folder);
            }
        });
    });
}

#[cfg(not(target_os = "linux"))]
fn notify_saved(_path: &Path) {}

fn open_folder(folder: &Path) {
    let _ = std::process::Command::new("xdg-open")
        .arg(folder)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "tau09-download-{tag}-{}-{unique}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn env_download_dir_wins() {
        let home = Path::new("/home/tester");
        let resolved = resolve_download_dir_from(
            Some("/data/downloads"),
            Some("XDG_DOWNLOAD_DIR=\"$HOME/Other\""),
            Some(home),
        );
        assert_eq!(resolved, PathBuf::from("/data/downloads"));
    }

    #[test]
    fn user_dirs_download_is_honored() {
        let home = Path::new("/home/tester");
        let resolved = resolve_download_dir_from(
            None,
            Some("# comment\nXDG_DOWNLOAD_DIR=\"$HOME/Files\""),
            Some(home),
        );
        assert_eq!(resolved, PathBuf::from("/home/tester/Files"));
    }

    #[test]
    fn fallback_is_home_downloads() {
        let home = Path::new("/home/tester");
        assert_eq!(
            resolve_download_dir_from(None, None, Some(home)),
            PathBuf::from("/home/tester/Downloads")
        );
        assert_eq!(
            resolve_download_dir_from(Some(""), Some("no match here"), Some(home)),
            PathBuf::from("/home/tester/Downloads")
        );
    }

    #[test]
    fn unique_names_never_overwrite_existing_files() {
        let dir = temp_dir("unique");
        std::fs::write(dir.join("report.pdf"), b"first").unwrap();
        let path = unique_download_path(&dir, "report.pdf");
        assert_eq!(path.file_name().unwrap(), "report (1).pdf");
        let second = unique_download_path(&dir, "report.pdf");
        assert_eq!(second.file_name().unwrap(), "report (2).pdf");
        let bare = unique_download_path(&dir, "archive");
        assert_eq!(bare.file_name().unwrap(), "archive");
        let bare_second = unique_download_path(&dir, "archive");
        assert_eq!(bare_second.file_name().unwrap(), "archive (1)");
        assert_eq!(std::fs::read(dir.join("report.pdf")).unwrap(), b"first");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn suggested_name_sanitizes_and_falls_back_to_url() {
        let url = tauri::Url::parse("http://127.0.0.1:9/files/my%20file.zip?x=1").unwrap();
        assert_eq!(suggested_file_name(Path::new("/tmp"), &url), "my file.zip");
        assert_eq!(
            suggested_file_name(Path::new("/tmp/.."), &url),
            "my file.zip"
        );
        let root = tauri::Url::parse("http://127.0.0.1:9/").unwrap();
        assert_eq!(
            suggested_file_name(Path::new("/"), &root),
            FALLBACK_DOWNLOAD_NAME
        );
    }

    #[test]
    fn sanitize_and_percent_decode() {
        assert_eq!(sanitize_file_name("a/b.txt").as_deref(), Some("b.txt"));
        assert_eq!(sanitize_file_name(".."), None);
        assert_eq!(sanitize_file_name(""), None);
        assert_eq!(percent_decode("my%20file%2Ezip"), "my file.zip");
        assert_eq!(percent_decode("100%"), "100%");
    }
}
