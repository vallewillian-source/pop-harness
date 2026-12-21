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

static LOCAL_SESSION_LAST_GRANT: std::sync::LazyLock<std::sync::Mutex<Option<std::time::Instant>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(None));

fn local_session_rate_window_allows(
    last: Option<std::time::Instant>,
    now: std::time::Instant,
) -> bool {
    match last {
        Some(previous) => now.duration_since(previous) >= std::time::Duration::from_millis(1000),
        None => true,
    }
}

fn local_session_rate_allows(now: std::time::Instant) -> bool {
    let mut last = LOCAL_SESSION_LAST_GRANT.lock().expect("local session lock");
    if !local_session_rate_window_allows(*last, now) {
        return false;
    }
    *last = Some(now);
    true
}

#[tauri::command]
pub async fn console_host_local_session(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<Option<Value>, String> {
    if !is_trusted_server_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    let Ok(url) = webview.url() else {
        return Ok(None);
    };
    let Some(current_origin) = origin_for_current_url(url.as_str()) else {
        return Ok(None);
    };
    let Some(session) = state.local.managed_session() else {
        return Ok(None);
    };
    if current_origin != session.origin {
        return Ok(None);
    }
    if !local_session_rate_allows(std::time::Instant::now()) {
        return Ok(None);
    }
    Ok(Some(serde_json::json!({"token": session.token})))
}
