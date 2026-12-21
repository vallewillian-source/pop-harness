use crate::menu;
use crate::shell_glue::AppState;
use poph_desktop_tauri_core::shell::{CancelAction, SaveServerResult};
use serde_json::Value;
use tauri::{AppHandle, Manager, State};

pub const SMOKE_HOOKS_ENV: &str = "POPH_SMOKE_HOOKS";
pub const SMOKE_HOOKS_FLAG: &str = "--pop-smoke-hooks";
pub const PROOF_HOOKS_ENV: &str = "POPH_PROOF_HOOKS";
pub const PROOF_HOOKS_FLAG: &str = "--pop-proof-hooks";

pub fn proof_hooks_enabled(env_value: Option<&str>, argv: &[String]) -> bool {
    let Some(raw) = env_value else {
        return false;
    };
    if raw.trim().is_empty() {
        return false;
    }
    argv.iter().any(|arg| arg == PROOF_HOOKS_FLAG)
}

pub fn smoke_hooks_enabled(
    env_value: Option<&str>,
    is_packaged: bool,
    argv: &[String],
    debug_build: bool,
    packaged_release: bool,
) -> bool {
    let Some(raw) = env_value else {
        return false;
    };
    if raw.trim().is_empty() {
        return false;
    }
    if !debug_build && packaged_release {
        return false;
    }
    let flag = argv.iter().any(|arg| arg == SMOKE_HOOKS_FLAG);
    !(is_packaged && !flag)
}

fn is_trusted_hook_sender(webview: &tauri::Webview, state: &AppState) -> bool {
    crate::console_host::is_trusted_server_sender(webview, state)
        || crate::ipc_desktop::is_trusted_app_sender(webview, state)
}

#[tauri::command]
pub async fn smoke_menu_event(
    webview: tauri::Webview,
    state: State<'_, AppState>,
    action: String,
) -> Result<bool, String> {
    if !state.shared.smoke_hooks() {
        return Err("Smoke hooks are not available".to_string());
    }
    if !is_trusted_hook_sender(&webview, &state) {
        return Err(crate::ipc_desktop::untrusted_sender_error());
    }
    let item_id = match action.as_str() {
        "change-server" => menu::MENU_ID_CHANGE_SERVER,
        "local-server" => menu::MENU_ID_LOCAL_SERVER,
        "quit" => menu::MENU_ID_QUIT,
        "reload" => menu::MENU_ID_RELOAD,
        _ => return Err("Unknown smoke menu action".to_string()),
    };
    if action == "quit" {
        let handle = state.shared.app_handle().clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            menu::dispatch_menu_id(&handle, menu::MENU_ID_QUIT);
        });
        return Ok(true);
    }
    menu::dispatch_menu_id(state.shared.app_handle(), item_id);
    Ok(true)
}

#[tauri::command]
pub async fn smoke_menu_state(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    if !state.shared.smoke_hooks() {
        return Err("Smoke hooks are not available".to_string());
    }
    if !is_trusted_hook_sender(&webview, &state) {
        return Err(crate::ipc_desktop::untrusted_sender_error());
    }
    Ok(menu::describe_menu_model(state.shell.profile()))
}

#[tauri::command]
pub async fn smoke_window_state(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    if !state.shared.smoke_hooks() {
        return Err("Smoke hooks are not available".to_string());
    }
    if !is_trusted_hook_sender(&webview, &state) {
        return Err(crate::ipc_desktop::untrusted_sender_error());
    }
    let handle: &AppHandle = state.shared.app_handle();
    let title = handle
        .get_webview_window("main")
        .and_then(|window| window.title().ok());
    let url = handle
        .get_webview_window("main")
        .and_then(|window| window.url().ok())
        .map(|value| value.to_string());
    let windows = handle.webview_windows().len();
    Ok(serde_json::json!({ "title": title, "url": url, "windows": windows }))
}

#[tauri::command]
pub async fn proof_switch_server(
    webview: tauri::Webview,
    state: State<'_, AppState>,
    origin: String,
) -> Result<bool, String> {
    if !state.shared.proof_hooks() {
        return Err("Proof hooks are not available".to_string());
    }
    if !crate::console_host::is_trusted_server_webview(&webview, &state.shared) {
        return Err(crate::ipc_desktop::untrusted_sender_error());
    }
    state.shell.cancel(Some(CancelAction::ChangeServer)).await;
    let probe = state.shell.test_server(&origin).await;
    if !probe.is_ok() {
        return Err("Proof server probe failed".to_string());
    }
    match state.shell.save_server(&origin).await {
        SaveServerResult::Ok { .. } => Ok(true),
        SaveServerResult::Err(code) => Err(code.as_str().to_string()),
    }
}

#[tauri::command]
pub async fn proof_quit(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    if !state.shared.proof_hooks() {
        return Err("Proof hooks are not available".to_string());
    }
    if !crate::console_host::is_trusted_server_webview(&webview, &state.shared) {
        return Err(crate::ipc_desktop::untrusted_sender_error());
    }
    let handle = state.shared.app_handle().clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        handle.exit(0);
    });
    Ok(true)
}
