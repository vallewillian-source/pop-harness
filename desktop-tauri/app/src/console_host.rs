use crate::ipc_desktop::untrusted_sender_error;
use crate::shell_glue::AppState;
use poph_desktop_tauri_core::guards::origin_for_current_url;
use serde_json::Value;
use tauri::State;

pub(crate) fn is_trusted_server_sender(webview: &tauri::Webview, state: &AppState) -> bool {
    let Ok(url) = webview.url() else {
        return false;
    };
    let Some(origin) = origin_for_current_url(url.as_str()) else {
        return false;
    };
    state.shared.guard_context().server_origin.as_deref() == Some(origin.as_str())
}

#[tauri::command]
pub async fn console_host_is_supported(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    if !is_trusted_server_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    Ok(false)
}

#[tauri::command]
pub async fn console_host_notify(
    webview: tauri::Webview,
    state: State<'_, AppState>,
    input: Value,
) -> Result<bool, String> {
    if !is_trusted_server_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    let _ = input;
    Ok(false)
}

#[tauri::command]
pub async fn console_host_local_session(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<Option<Value>, String> {
    if !is_trusted_server_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    Ok(None)
}
