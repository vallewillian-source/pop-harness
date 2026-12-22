use crate::ipc_desktop::untrusted_sender_error;
use crate::notifications::NotificationState;
use crate::shell_glue::{AppState, Shared};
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

pub(crate) fn is_trusted_server_webview(webview: &tauri::Webview, shared: &Shared) -> bool {
    let Ok(url) = webview.url() else {
        return false;
    };
    let Some(origin) = origin_for_current_url(url.as_str()) else {
        return false;
    };
    shared.guard_context().server_origin.as_deref() == Some(origin.as_str())
}

#[tauri::command]
pub async fn console_host_is_supported(
    webview: tauri::Webview,
    notifications: State<'_, NotificationState>,
) -> Result<bool, String> {
    let shared = notifications.shared.clone();
    if !is_trusted_server_webview(&webview, &shared) {
        return Err(untrusted_sender_error());
    }
    let manager = notifications.manager.clone();
    tauri::async_runtime::spawn_blocking(move || manager.is_supported())
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn console_host_notify(
    webview: tauri::Webview,
    notifications: State<'_, NotificationState>,
    input: Value,
) -> Result<bool, String> {
    let shared = notifications.shared.clone();
    if !is_trusted_server_webview(&webview, &shared) {
        return Err(untrusted_sender_error());
    }
    let sender = webview.label().to_string();
    let manager = notifications.manager.clone();
    tauri::async_runtime::spawn_blocking(move || manager.notify(&sender, &input))
        .await
        .map_err(|error| error.to_string())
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

fn local_session_payload(
    current_origin: Option<&str>,
    session: Option<poph_desktop_tauri_core::local::controller::ManagedSession>,
) -> Option<Value> {
    let session = session?;
    if current_origin != Some(session.origin.as_str()) {
        return None;
    }
    Some(serde_json::json!({"token": session.token}))
}

#[tauri::command]
pub async fn console_host_page_ready(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    if !is_trusted_server_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    state.shared.note_remote_page_ready();
    Ok(true)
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
    let current_origin = origin_for_current_url(url.as_str());
    let Some(payload) =
        local_session_payload(current_origin.as_deref(), state.local.managed_session())
    else {
        return Ok(None);
    };
    if !local_session_rate_allows(std::time::Instant::now()) {
        return Ok(None);
    }
    Ok(Some(payload))
}

#[cfg(test)]
mod tests {
    use super::*;
    use poph_desktop_tauri_core::local::controller::ManagedSession;
    use std::time::{Duration, Instant};

    fn session() -> ManagedSession {
        ManagedSession {
            origin: "http://127.0.0.1:7480".to_string(),
            token: "poph_gt_test".to_string(),
        }
    }

    #[test]
    fn local_session_payload_requires_the_managed_local_origin() {
        let payload = local_session_payload(Some("http://127.0.0.1:7480"), Some(session()))
            .expect("matching origin returns a token payload");
        assert_eq!(payload, serde_json::json!({"token": "poph_gt_test"}));
        assert_eq!(
            local_session_payload(Some("http://127.0.0.1:18491"), Some(session())),
            None
        );
        assert_eq!(
            local_session_payload(Some("http://localhost:7480"), Some(session())),
            None
        );
        assert_eq!(local_session_payload(None, Some(session())), None);
        assert_eq!(
            local_session_payload(Some("http://127.0.0.1:7480"), None),
            None
        );
    }

    #[test]
    fn local_session_rate_window_allows_one_grant_per_second() {
        let start = Instant::now();
        assert!(local_session_rate_window_allows(None, start));
        assert!(!local_session_rate_window_allows(
            Some(start),
            start + Duration::from_millis(999)
        ));
        assert!(local_session_rate_window_allows(
            Some(start),
            start + Duration::from_millis(1000)
        ));
    }
}
