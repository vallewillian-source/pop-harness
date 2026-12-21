use tauri::Runtime;

pub fn handle_download<R: Runtime>(
    _webview: tauri::Webview<R>,
    _event: tauri::webview::DownloadEvent<'_>,
) -> bool {
    true
}
