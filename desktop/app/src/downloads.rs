use poph_desktop_tauri_core::downloads::saved_notice_for;
use std::path::Path;
use tauri::Runtime;
use tauri::webview::DownloadEvent;

#[cfg(test)]
pub use poph_desktop_tauri_core::downloads::resolve_download_dir_from;
pub use poph_desktop_tauri_core::downloads::{
    FALLBACK_DOWNLOAD_NAME, percent_decode, resolve_download_dir, sanitize_file_name,
    unique_download_path,
};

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
    let notice = saved_notice_for(path);
    std::thread::spawn(move || {
        let shown = notify_rust::Notification::new()
            .summary(&notice.title)
            .action("default", "Open folder")
            .show();
        let Ok(handle) = shown else {
            return;
        };
        handle.wait_for_action(|action| {
            if action == "default" {
                open_folder(&notice.folder);
            }
        });
    });
}

#[cfg(not(target_os = "linux"))]
fn notify_saved(path: &Path) {
    let notice = saved_notice_for(path);
    std::thread::spawn(move || {
        let shown = notify_rust::Notification::new()
            .summary(&notice.title)
            .action("default", "Open folder")
            .show();
        let Ok(handle) = shown else {
            return;
        };
        let _ = handle.wait_for_response(|response: &notify_rust::NotificationResponse| {
            let clicked = matches!(response, notify_rust::NotificationResponse::Default)
                || matches!(
                    response,
                    notify_rust::NotificationResponse::Action(name) if name == "default"
                );
            if clicked {
                open_folder(&notice.folder);
            }
        });
    });
}

fn open_folder(folder: &Path) {
    let _ = crate::opener::open_path(&folder.to_string_lossy());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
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
        std::fs::write(&path, b"second").unwrap();
        let second = unique_download_path(&dir, "report.pdf");
        assert_eq!(second.file_name().unwrap(), "report (2).pdf");
        let bare = unique_download_path(&dir, "archive");
        assert_eq!(bare.file_name().unwrap(), "archive");
        std::fs::write(&bare, b"bare").unwrap();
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
