use crate::shell_glue::AppState;
use poph_desktop_tauri_core::guards::origin_for_current_url;
use poph_desktop_tauri_core::probe::ProbeResult;
use poph_desktop_tauri_core::shell::{CancelAction, SaveServerResult, ServerChoice};
use serde_json::{Value, json};
use tauri::State;

const APP_PAGE_PATHS: [&str; 4] = [
    "/connect.html",
    "/offline.html",
    "/setup.html",
    "/local-server.html",
];

pub(crate) fn untrusted_sender_error() -> String {
    "Untrusted IPC sender".to_string()
}

pub(crate) fn is_trusted_app_sender(webview: &tauri::Webview, state: &AppState) -> bool {
    let Ok(url) = webview.url() else {
        return false;
    };
    let text = url.as_str();
    if text.contains('\\')
        || text.to_ascii_lowercase().contains("%2e")
        || text.to_ascii_lowercase().contains("%2f")
        || text.to_ascii_lowercase().contains("%5c")
    {
        return false;
    }
    if url
        .path()
        .split('/')
        .any(|segment| segment == "." || segment == "..")
    {
        return false;
    }
    if origin_for_current_url(text).as_deref() != Some(state.shared.app_origin.as_str()) {
        return false;
    }
    if APP_PAGE_PATHS.contains(&url.path()) {
        return true;
    }
    state.shared.proof_hooks() && url.path() == "/probe-local.html"
}

pub(crate) fn probe_result_value(result: &ProbeResult) -> Value {
    match result {
        ProbeResult::Ok(success) => json!({
            "ok": true,
            "productName": success.product_name,
            "loginUrl": success.login_url,
        }),
        ProbeResult::Err(code) => json!({
            "ok": false,
            "code": code.as_str(),
        }),
    }
}

#[tauri::command]
pub async fn desktop_get_server(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    let server_state = state.shell.server_state().await;
    serde_json::to_value(server_state).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn desktop_test_server(
    webview: tauri::Webview,
    state: State<'_, AppState>,
    input: String,
) -> Result<Value, String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    let result = state.shell.test_server(&input).await;
    Ok(probe_result_value(&result))
}

#[tauri::command]
pub async fn desktop_save_server(
    webview: tauri::Webview,
    state: State<'_, AppState>,
    origin: String,
) -> Result<Value, String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    let result = state.shell.save_server(&origin).await;
    Ok(match result {
        SaveServerResult::Ok { origin } => json!({"ok": true, "origin": origin}),
        SaveServerResult::Err(code) => json!({"ok": false, "code": code.as_str()}),
    })
}

#[tauri::command]
pub async fn desktop_cancel(
    webview: tauri::Webview,
    state: State<'_, AppState>,
    action: Option<String>,
) -> Result<(), String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    let parsed = match action {
        None => None,
        Some(value) => match CancelAction::parse(&value) {
            Some(parsed) => Some(parsed),
            None => return Err("Invalid cancel action".to_string()),
        },
    };
    state.shell.cancel(parsed).await;
    Ok(())
}

#[tauri::command]
pub async fn desktop_retry(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    let result = state.shell.retry().await;
    Ok(match result {
        poph_desktop_tauri_core::shell::RetryResult::Ok => json!({"ok": true}),
        poph_desktop_tauri_core::shell::RetryResult::Err(code) => {
            json!({"ok": false, "code": code.as_str()})
        }
    })
}

#[tauri::command]
pub async fn desktop_locale(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    serde_json::to_value(state.shell.locale_value()).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn desktop_choose(
    webview: tauri::Webview,
    state: State<'_, AppState>,
    choice: String,
) -> Result<(), String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    let parsed = ServerChoice::parse(&choice).ok_or_else(|| "Invalid server choice".to_string())?;
    state.shell.choose(parsed).await;
    Ok(())
}

#[tauri::command]
pub async fn desktop_back_to_choice(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<(), String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    state.shell.back_to_choice().await;
    Ok(())
}
