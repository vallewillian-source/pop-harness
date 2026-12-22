use crate::background::BackgroundState;
use crate::ipc_desktop::{is_trusted_app_sender, untrusted_sender_error};
use crate::shell_glue::AppState;
use async_trait::async_trait;
use poph_desktop_tauri_core::local::controller::{
    LocalFolderKind, LocalLlmTestInput, LocalServerController, MAX_LLM_KEY, MAX_LLM_MODEL,
    MAX_LLM_URL, parse_local_settings_update,
};
use poph_desktop_tauri_core::local::types::{LocalServerState, ProvisionStepId};
use poph_desktop_tauri_core::shell::LocalServerPort;
use serde::Serialize;
use serde_json::{Map, Value};
use std::sync::Arc;
use tauri::State;

pub struct LocalPort {
    local: Arc<LocalServerController>,
    background: Arc<BackgroundState>,
}

impl LocalPort {
    pub fn new(local: Arc<LocalServerController>, background: Arc<BackgroundState>) -> Self {
        Self { local, background }
    }
}

#[async_trait]
impl LocalServerPort for LocalPort {
    fn configured(&self) -> bool {
        self.local.configured()
    }

    fn is_active(&self) -> bool {
        self.local.is_active()
    }

    fn local_origin(&self) -> Option<String> {
        self.local.local_origin()
    }

    async fn start(&self) -> Result<LocalServerState, String> {
        let state = self.local.start().await;
        self.background.sync_tray();
        Ok(state)
    }

    async fn stop(&self) -> Result<LocalServerState, String> {
        let state = self.local.stop().await;
        self.background.sync_tray();
        Ok(state)
    }
}

fn to_value<T: Serialize>(value: &T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|error| error.to_string())
}

fn utf16_len(value: &str) -> usize {
    value.encode_utf16().count()
}

pub fn parse_step(value: &str) -> Option<ProvisionStepId> {
    ProvisionStepId::from_name(value)
}

pub fn parse_folder_kind(value: &str) -> Option<LocalFolderKind> {
    match value {
        "data" => Some(LocalFolderKind::Data),
        "logs" => Some(LocalFolderKind::Logs),
        _ => None,
    }
}

fn has_only_keys(record: &Map<String, Value>, allowed: &[&str]) -> bool {
    record.keys().all(|key| allowed.contains(&key.as_str()))
}

pub fn parse_llm_test_input(value: &Value) -> Option<LocalLlmTestInput> {
    let record = value.as_object()?;
    if !has_only_keys(record, &["urlBase", "model", "apiKey"]) {
        return None;
    }
    let url_base = record.get("urlBase")?.as_str()?;
    if url_base.trim().is_empty() || utf16_len(url_base) > MAX_LLM_URL || url_base.contains('\0') {
        return None;
    }
    let model = record.get("model")?.as_str()?;
    if model.trim().is_empty() || utf16_len(model) > MAX_LLM_MODEL || model.contains('\0') {
        return None;
    }
    let api_key = match record.get("apiKey") {
        None | Some(Value::Null) => None,
        Some(Value::String(key)) => {
            if utf16_len(key) > MAX_LLM_KEY || key.contains('\0') {
                return None;
            }
            Some(key.clone())
        }
        Some(_) => return None,
    };
    Some(LocalLlmTestInput {
        url_base: url_base.to_string(),
        model: model.to_string(),
        api_key,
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
    to_value(&state.local.get_state())
}

#[tauri::command]
pub async fn desktop_local_check(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    let outcome = state.local.check().await;
    to_value(&outcome)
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
    let parsed = parse_step(&step).ok_or_else(|| "Invalid provisioning step".to_string())?;
    let outcome = state.local.run_step(parsed).await;
    to_value(&outcome)
}

#[tauri::command]
pub async fn desktop_local_cancel(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    state.local.cancel();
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
    to_value(&state.local.get_settings())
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
    if parse_local_settings_update(&update).is_none() {
        return Err("Invalid local settings".to_string());
    }
    let result = state.local.set_settings(&update);
    to_value(&result)
}

#[tauri::command]
pub async fn desktop_local_start(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    let result = state.local.start().await;
    state.background.sync_tray();
    to_value(&result)
}

#[tauri::command]
pub async fn desktop_local_stop(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    let result = state.local.stop().await;
    state.background.sync_tray();
    to_value(&result)
}

#[tauri::command]
pub async fn desktop_local_restart(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    let result = state.local.restart().await;
    state.background.sync_tray();
    to_value(&result)
}

#[tauri::command]
pub async fn desktop_local_reveal_token(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    if !is_trusted_app_sender(&webview, &state) {
        return Err(untrusted_sender_error());
    }
    let result = state.local.reveal_token();
    to_value(&result)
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
    let parsed = parse_folder_kind(&kind).ok_or_else(|| "Invalid folder kind".to_string())?;
    let result = state.local.open_folder(parsed).await;
    to_value(&result)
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
    let parsed =
        parse_llm_test_input(&input).ok_or_else(|| "Invalid LLM test input".to_string())?;
    let result = state.local.test_llm(&parsed).await;
    to_value(&result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn llm_test_input_accepts_valid_payloads() {
        let minimal = parse_llm_test_input(&json!({
            "urlBase": "https://llm.example.test/v1",
            "model": "model-a"
        }))
        .expect("minimal input");
        assert_eq!(minimal.url_base, "https://llm.example.test/v1");
        assert_eq!(minimal.model, "model-a");
        assert_eq!(minimal.api_key, None);
        let full = parse_llm_test_input(&json!({
            "urlBase": "https://llm.example.test/v1",
            "model": "model-a",
            "apiKey": "sk-secret"
        }))
        .expect("full input");
        assert_eq!(full.api_key.as_deref(), Some("sk-secret"));
        let null_key = parse_llm_test_input(&json!({
            "urlBase": "https://llm.example.test/v1",
            "model": "model-a",
            "apiKey": null
        }))
        .expect("null key");
        assert_eq!(null_key.api_key, None);
    }

    #[test]
    fn llm_test_input_rejects_invalid_payloads() {
        let long_url = "x".repeat(2049);
        let long_model = "m".repeat(257);
        let long_key = "k".repeat(8193);
        let bad_values = vec![
            json!(null),
            json!("localhost"),
            json!([]),
            json!({}),
            json!({"urlBase": "https://llm.example.test/v1"}),
            json!({"urlBase": "", "model": "model-a"}),
            json!({"urlBase": "   ", "model": "model-a"}),
            json!({"urlBase": "https://llm.example.test/v1", "model": ""}),
            json!({"urlBase": "https://llm.example.test/v1", "model": "   "}),
            json!({"urlBase": "https://llm.example.test/v1", "model": "model-a", "apiKey": 5}),
            json!({"urlBase": "https://llm.example.test/v1", "model": "model-a", "unknown": true}),
            json!({"urlBase": long_url, "model": "model-a"}),
            json!({"urlBase": "https://llm.example.test/v1", "model": long_model}),
            json!({"urlBase": "https://llm.example.test/v1", "model": "model-a", "apiKey": long_key}),
            json!({"urlBase": "https://llm.example.test/v1\u{0}", "model": "model-a"}),
        ];
        for bad in bad_values {
            assert_eq!(parse_llm_test_input(&bad), None, "accepted {bad}");
        }
    }

    #[test]
    fn provisioning_steps_match_the_contract() {
        for step in [
            "check",
            "config",
            "migrate",
            "model",
            "token",
            "organization",
        ] {
            assert_eq!(parse_step(step).map(ProvisionStepId::as_str), Some(step));
        }
        for bad in ["", "bogus", "CHECK", "setup"] {
            assert_eq!(parse_step(bad), None);
        }
    }

    #[test]
    fn folder_kinds_match_the_contract() {
        assert_eq!(parse_folder_kind("data"), Some(LocalFolderKind::Data));
        assert_eq!(parse_folder_kind("logs"), Some(LocalFolderKind::Logs));
        for bad in ["", "other", "DATA", "config"] {
            assert_eq!(parse_folder_kind(bad), None);
        }
    }

    #[test]
    fn settings_updates_reject_strictly_invalid_shapes() {
        let long_url = "x".repeat(2049);
        let long_name = "a".repeat(201);
        let long_key = "k".repeat(8193);
        let bad_values = vec![
            json!("start"),
            json!([]),
            json!({"unknown": true}),
            json!({"startAtLogin": "yes"}),
            json!({"keepRunning": 1}),
            json!({"setup": null}),
            json!({"setup": []}),
            json!({"setup": {"unknown": true}}),
            json!({"setup": {"organizationName": 5}}),
            json!({"setup": {"installModel": "yes"}}),
            json!({"setup": {"llmApiKey": 42}}),
            json!({"setup": {"llmUrlBase": long_url}}),
            json!({"setup": {"organizationName": long_name}}),
            json!({"setup": {"llmApiKey": long_key}}),
            json!({"startAtLogin": true, "extra": 1}),
        ];
        for bad in bad_values {
            assert!(
                parse_local_settings_update(&bad).is_none(),
                "accepted {bad}"
            );
        }
        let update = json!({
            "startAtLogin": true,
            "keepRunning": false,
            "setup": {
                "organizationName": "Acme",
                "departmentName": null,
                "defaultLocale": "en-US",
                "llmUrlBase": "https://llm.example/v1",
                "llmModel": "model-a",
                "installModel": false,
                "llmApiKey": "sk-test"
            }
        });
        assert!(parse_local_settings_update(&update).is_some());
        assert!(parse_local_settings_update(&json!({})).is_some());
    }
}
