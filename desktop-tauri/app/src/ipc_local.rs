use crate::ipc_desktop::{is_trusted_app_sender, untrusted_sender_error};
use crate::shell_glue::AppState;
use poph_desktop_tauri_core::local::types::{ProvisionStepId, empty_local_server_state};
use serde_json::{Value, json};
use tauri::State;

fn empty_state_value() -> Value {
    serde_json::to_value(empty_local_server_state()).unwrap_or_else(|_| json!({}))
}

fn step_outcome_value(step: &str) -> Value {
    json!({
        "step": step,
        "ok": false,
        "skipped": false,
        "cancelled": false,
        "output": "",
        "error": {
            "code": "not_implemented",
            "message": "Local server integration is not available",
            "step": step,
        },
        "state": empty_state_value(),
    })
}

fn default_settings_snapshot() -> Value {
    json!({
        "startAtLogin": false,
        "keepRunning": false,
        "setup": {
            "organizationName": null,
            "departmentName": null,
            "defaultLocale": null,
            "llmUrlBase": null,
            "llmModel": null,
            "installModel": false,
            "hasLlmKey": false,
        },
    })
}

#[tauri::command]
pub async fn desktop_local_state(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    Ok(empty_state_value())
}

#[tauri::command]
pub async fn desktop_local_check(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    Ok(step_outcome_value("check"))
}

#[tauri::command]
pub async fn desktop_local_run_step(
    webview: tauri::Webview,
    state: State<'_, AppState>,
    step: String,
) -> Result<Value, String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    let parsed =
        ProvisionStepId::from_name(&step).ok_or_else(|| "Invalid provisioning step".to_string())?;
    Ok(step_outcome_value(parsed.as_str()))
}

#[tauri::command]
pub async fn desktop_local_cancel(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    Ok(Value::Null)
}

#[tauri::command]
pub async fn desktop_local_settings_get(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    Ok(default_settings_snapshot())
}

#[tauri::command]
pub async fn desktop_local_settings_set(
    webview: tauri::Webview,
    state: State<'_, AppState>,
    update: Value,
) -> Result<Value, String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    let _ = update;
    Ok(json!({"ok": false, "code": "write_failed"}))
}

#[tauri::command]
pub async fn desktop_local_start(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    Ok(empty_state_value())
}

#[tauri::command]
pub async fn desktop_local_stop(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    Ok(empty_state_value())
}

#[tauri::command]
pub async fn desktop_local_restart(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    Ok(empty_state_value())
}

#[tauri::command]
pub async fn desktop_local_reveal_token(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    Ok(json!({"ok": false, "code": "token_unavailable"}))
}

#[tauri::command]
pub async fn desktop_local_open_folder(
    webview: tauri::Webview,
    state: State<'_, AppState>,
    kind: String,
) -> Result<Value, String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    if kind != "data" && kind != "logs" {
        return Err("Invalid folder kind".to_string());
    }
    Ok(json!({"ok": false, "code": "open_failed"}))
}

#[tauri::command]
pub async fn desktop_local_test_llm(
    webview: tauri::Webview,
    state: State<'_, AppState>,
    input: Value,
) -> Result<Value, String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    let _ = input;
    Ok(json!({"ok": false, "code": "unreachable"}))
}
