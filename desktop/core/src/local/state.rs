use crate::local::private_fs;
use crate::local::types::{
    LocalServerState, LocalServerStatus, ProvisionStepId, canonical_steps, empty_local_server_state,
};
use serde_json::Value;
use std::fs;
use std::io;
use std::path::Path;

pub const STATE_FILE_MODE: u32 = private_fs::PRIVATE_FILE_MODE;

pub const STATE_DIR_MODE: u32 = private_fs::PRIVATE_DIR_MODE;

pub(crate) fn write_file_atomic(path: &Path, content: &str, mode: u32) -> io::Result<()> {
    private_fs::write_file_atomic(path, content.as_bytes(), STATE_DIR_MODE, mode)
}

fn string_field(record: &serde_json::Map<String, Value>, name: &str) -> Option<String> {
    match record.get(name) {
        Some(Value::String(value)) => Some(value.clone()),
        _ => None,
    }
}

fn parse_steps(
    record: &serde_json::Map<String, Value>,
    canonical_order: bool,
) -> Vec<ProvisionStepId> {
    let raw = match record.get("completedSteps") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let steps: Vec<ProvisionStepId> = raw
        .iter()
        .filter_map(|item| match item {
            Value::String(text) => ProvisionStepId::from_name(text),
            _ => None,
        })
        .collect();
    if canonical_order {
        canonical_steps(&steps)
    } else {
        steps
    }
}

pub fn read_local_server_state(state_path: &Path) -> LocalServerState {
    let text = match fs::read_to_string(state_path) {
        Ok(text) => text,
        Err(_) => return empty_local_server_state(),
    };
    let parsed: Value = match serde_json::from_str(&text) {
        Ok(parsed) => parsed,
        Err(_) => return empty_local_server_state(),
    };
    let record = match parsed.as_object() {
        Some(record) => record,
        None => return empty_local_server_state(),
    };
    let status = string_field(record, "status")
        .and_then(|value| LocalServerStatus::from_name(&value))
        .unwrap_or(LocalServerStatus::Stopped);
    let port = match record.get("port") {
        Some(Value::Number(number)) => match number.as_u64() {
            Some(value) if value > 0 => u32::try_from(value).ok(),
            _ => None,
        },
        _ => None,
    };
    LocalServerState {
        status,
        port,
        version: string_field(record, "version"),
        last_error: string_field(record, "lastError"),
        updated_at: string_field(record, "updatedAt"),
        completed_steps: parse_steps(record, true),
    }
}

pub fn read_state_file_strict(state_path: &Path) -> Option<LocalServerState> {
    let text = fs::read_to_string(state_path).ok()?;
    let parsed: Value = serde_json::from_str(&text).ok()?;
    let record = parsed.as_object()?;
    let status_name = string_field(record, "status")?;
    let status = LocalServerStatus::from_name(&status_name)?;
    let port = match record.get("port") {
        Some(Value::Number(number)) => number.as_u64().and_then(|value| u32::try_from(value).ok()),
        _ => None,
    };
    Some(LocalServerState {
        status,
        port,
        version: string_field(record, "version"),
        last_error: string_field(record, "lastError"),
        updated_at: string_field(record, "updatedAt"),
        completed_steps: parse_steps(record, false),
    })
}

pub fn render_state_json(state: &LocalServerState) -> String {
    let canonical = state.clone().canonical();
    let mut text = serde_json::to_string_pretty(&canonical).unwrap_or_else(|_| "{}".to_string());
    text.push('\n');
    text
}

pub fn write_local_server_state(state_path: &Path, state: &LocalServerState) -> Result<(), String> {
    let content = render_state_json(state);
    write_file_atomic(state_path, &content, STATE_FILE_MODE)
        .map_err(|_| format!("could not write state file: {}", state_path.display()))
}
