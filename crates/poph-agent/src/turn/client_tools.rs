use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use poph_core::llm::Tool;
use poph_types::TurnId;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::oneshot;

pub const NAME_UI_ACT: &str = "ui_act";
pub const NAME_UI_READ: &str = "ui_read";
pub const CHANNEL_ASSISTANT: &str = "assistant";
pub const DEFAULT_CALL_LIMIT: u32 = 12;
pub const DEFAULT_CALL_TIMEOUT_MS: u64 = 10_000;

pub const REASON_CALL_LIMIT: &str = "call_limit_exceeded";
pub const REASON_CANCELLED: &str = "cancelled";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Focus {
        id: String,
    },
    Fill {
        id: String,
        value: String,
    },
    Select {
        id: String,
        value: String,
    },
    Toggle {
        id: String,
        value: String,
    },
    Click {
        id: String,
    },
    Navigate {
        route: String,
    },
    Scroll {
        direction: String,
    },
    Highlight {
        id: String,
        tip: String,
    },
    WaitFor {
        screen: String,
    },
    #[serde(rename = "read")]
    Read {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        screen: Option<bool>,
    },
}

impl Action {
    fn validate(&self) -> Result<(), String> {
        match self {
            Self::Focus { id } | Self::Click { id } => {
                require_id(id)?;
            }
            Self::Fill { id, .. } | Self::Select { id, .. } => {
                require_id(id)?;
            }
            Self::Highlight { id, .. } => {
                require_id(id)?;
            }
            Self::Toggle { id, value } => {
                require_id(id)?;
                if value != "on" && value != "off" {
                    return Err("`toggle` value must be `on` or `off`".to_owned());
                }
            }
            Self::Navigate { route } => {
                if route.trim().is_empty() {
                    return Err("`navigate` route must not be empty".to_owned());
                }
            }
            Self::Scroll { direction } => {
                if direction != "up" && direction != "down" {
                    return Err("`scroll` direction must be `up` or `down`".to_owned());
                }
            }
            Self::WaitFor { screen } => {
                if screen.trim().is_empty() {
                    return Err("`wait_for` screen must not be empty".to_owned());
                }
            }
            Self::Read { .. } => {
                return Err("`read` is not an action of `ui_act`".to_owned());
            }
        }
        Ok(())
    }
}

fn require_id(id: &str) -> Result<(), String> {
    if id.trim().is_empty() {
        Err("the action must carry an affordance `id`".to_owned())
    } else {
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ActArguments {
    actions: Vec<Action>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadArguments {
    id: Option<String>,
    screen: Option<bool>,
}

pub fn parse_call(name: &str, arguments: &Value) -> Result<Vec<Action>, String> {
    match name {
        NAME_UI_ACT => parse_act(arguments),
        NAME_UI_READ => parse_read(arguments),
        other => Err(format!("`{other}` is not a client tool")),
    }
}

pub fn parse_act(arguments: &Value) -> Result<Vec<Action>, String> {
    let parsed: ActArguments = serde_json::from_value(arguments.clone())
        .map_err(|error| format!("invalid `ui_act` arguments: {error}"))?;
    if parsed.actions.is_empty() {
        return Err("invalid `ui_act` arguments: `actions` must not be empty".to_owned());
    }
    for action in &parsed.actions {
        action.validate()?;
    }
    Ok(parsed.actions)
}

pub fn parse_read(arguments: &Value) -> Result<Vec<Action>, String> {
    let parsed: ReadArguments = serde_json::from_value(arguments.clone())
        .map_err(|error| format!("invalid `ui_read` arguments: {error}"))?;
    match (parsed.id, parsed.screen) {
        (Some(id), None) if !id.trim().is_empty() => Ok(vec![Action::Read {
            id: Some(id),
            screen: None,
        }]),
        (None, Some(true)) => Ok(vec![Action::Read {
            id: None,
            screen: Some(true),
        }]),
        (Some(_), None) => Err("invalid `ui_read` arguments: `id` must not be empty".to_owned()),
        (None, Some(false)) => {
            Err("invalid `ui_read` arguments: `screen` must be `true` when present".to_owned())
        }
        _ => Err(
            "invalid `ui_read` arguments: provide exactly one of `id` or `screen: true`".to_owned(),
        ),
    }
}

pub fn is_client_tool(name: &str) -> bool {
    name == NAME_UI_ACT || name == NAME_UI_READ
}

pub fn definitions() -> Vec<Tool> {
    vec![ui_act_definition(), ui_read_definition()]
}

fn ui_act_definition() -> Tool {
    let item = json!({
        "oneOf": [
            action_schema("focus", json!({"id": {"type": "string", "minLength": 1}}), &["type", "id"]),
            action_schema("fill", json!({"id": {"type": "string", "minLength": 1}, "value": {"type": "string"}}), &["type", "id", "value"]),
            action_schema("select", json!({"id": {"type": "string", "minLength": 1}, "value": {"type": "string"}}), &["type", "id", "value"]),
            action_schema("toggle", json!({"id": {"type": "string", "minLength": 1}, "value": {"type": "string", "enum": ["on", "off"]}}), &["type", "id", "value"]),
            action_schema("click", json!({"id": {"type": "string", "minLength": 1}}), &["type", "id"]),
            action_schema("navigate", json!({"route": {"type": "string", "minLength": 1}}), &["type", "route"]),
            action_schema("scroll", json!({"direction": {"type": "string", "enum": ["up", "down"]}}), &["type", "direction"]),
            action_schema("highlight", json!({"id": {"type": "string", "minLength": 1}, "tip": {"type": "string"}}), &["type", "id", "tip"]),
            action_schema("wait_for", json!({"screen": {"type": "string", "minLength": 1}}), &["type", "screen"]),
        ]
    });
    Tool {
        name: NAME_UI_ACT.to_owned(),
        description: "Runs a batch of console actions. Every action targets an affordance id from the screen portrait, except navigate, scroll and wait_for. A commit click is stored in the approval tray and never executed.".to_owned(),
        parameters: json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["actions"],
            "properties": {
                "actions": {
                    "type": "array",
                    "minItems": 1,
                    "items": item,
                }
            }
        }),
    }
}

fn action_schema(kind: &str, properties: Value, required: &[&str]) -> Value {
    let mut map = properties.as_object().cloned().unwrap_or_default();
    map.insert("type".to_owned(), json!({"type": "string", "const": kind}));
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": required,
        "properties": Value::Object(map),
    })
}

fn ui_read_definition() -> Tool {
    Tool {
        name: NAME_UI_READ.to_owned(),
        description: "Reads the full value of one affordance, or the full screen portrait. Use it when the portrait only carries the beginning of a text or the first items of a list.".to_owned(),
        parameters: json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "id": {"type": "string", "minLength": 1},
                "screen": {"type": "boolean", "const": true},
            },
            "oneOf": [
                {"required": ["id"]},
                {"required": ["screen"]},
            ],
        }),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Ok,
    Unavailable,
    Stale,
    Refused,
    Timeout,
    Cancelled,
}

impl Outcome {
    pub fn as_text(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Unavailable => "unavailable",
            Self::Stale => "stale",
            Self::Refused => "refused",
            Self::Timeout => "timeout",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UiResult {
    pub outcome: Outcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot_diff: Option<String>,
}

impl UiResult {
    pub fn new(outcome: Outcome, snapshot_diff: Option<String>) -> Self {
        Self {
            outcome,
            snapshot_diff,
        }
    }

    pub fn text(&self) -> String {
        json!({
            "outcome": self.outcome.as_text(),
            "snapshot_diff": self.snapshot_diff,
        })
        .to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientError {
    UnknownCall,
    TurnEnded,
    LimitExceeded,
}

impl fmt::Display for ClientError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownCall => formatter.write_str("unknown client call"),
            Self::TurnEnded => formatter.write_str("the turn has already ended"),
            Self::LimitExceeded => formatter.write_str("client call limit exceeded"),
        }
    }
}

impl std::error::Error for ClientError {}

pub struct PendingCall {
    pub call_id: String,
    pub actions: Vec<Action>,
    pub receiver: oneshot::Receiver<UiResult>,
}

#[derive(Default)]
struct TurnState {
    calls: u32,
    pending: HashMap<String, oneshot::Sender<UiResult>>,
    completed: HashMap<String, UiResult>,
}

fn registry() -> &'static Mutex<HashMap<TurnId, TurnState>> {
    static REGISTRY: OnceLock<Mutex<HashMap<TurnId, TurnState>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock() -> std::sync::MutexGuard<'static, HashMap<TurnId, TurnState>> {
    registry().lock().unwrap_or_else(|error| error.into_inner())
}

pub struct TurnRegistration {
    turn: TurnId,
}

impl Drop for TurnRegistration {
    fn drop(&mut self) {
        finish_turn(self.turn);
    }
}

pub fn begin_turn(turn: TurnId) -> TurnRegistration {
    lock().entry(turn).or_default();
    TurnRegistration { turn }
}

pub fn finish_turn(turn: TurnId) {
    let senders: Vec<oneshot::Sender<UiResult>> = lock()
        .remove(&turn)
        .map(|state| state.pending.into_values().collect())
        .unwrap_or_default();
    for sender in senders {
        let _ = sender.send(UiResult::new(Outcome::Cancelled, None));
    }
}

pub fn cancel_turn(turn: TurnId) {
    finish_turn(turn);
}

pub fn begin_call(
    turn: TurnId,
    actions: Vec<Action>,
    limit: u32,
) -> Result<PendingCall, ClientError> {
    let mut registry = lock();
    let state = registry.entry(turn).or_default();
    if state.calls >= limit {
        return Err(ClientError::LimitExceeded);
    }
    state.calls = state.calls.saturating_add(1);
    let call_id = format!("{turn}.{}", state.calls);
    let (sender, receiver) = oneshot::channel();
    state.pending.insert(call_id.clone(), sender);
    Ok(PendingCall {
        call_id,
        actions,
        receiver,
    })
}

pub fn apply_ui_result(
    turn: TurnId,
    call_id: &str,
    outcome: Outcome,
    snapshot_diff: Option<String>,
) -> Result<UiResult, ClientError> {
    let (sender, result) = {
        let mut registry = lock();
        let Some(state) = registry.get_mut(&turn) else {
            return Err(ClientError::TurnEnded);
        };
        if let Some(first) = state.completed.get(call_id) {
            return Ok(first.clone());
        }
        let Some(sender) = state.pending.remove(call_id) else {
            return Err(ClientError::UnknownCall);
        };
        let result = UiResult::new(outcome, snapshot_diff);
        state.completed.insert(call_id.to_owned(), result.clone());
        (sender, result)
    };
    let _ = sender.send(result.clone());
    Ok(result)
}

pub fn expire(turn: TurnId, call_id: &str) -> UiResult {
    let result = UiResult::new(Outcome::Timeout, None);
    let sender = {
        let mut registry = lock();
        let Some(state) = registry.get_mut(&turn) else {
            return result;
        };
        if let Some(first) = state.completed.get(call_id) {
            return first.clone();
        }
        let sender = state.pending.remove(call_id);
        state.completed.insert(call_id.to_owned(), result.clone());
        sender
    };
    if let Some(sender) = sender {
        let _ = sender.send(result.clone());
    }
    result
}

pub fn default_timeout() -> Duration {
    Duration::from_millis(DEFAULT_CALL_TIMEOUT_MS)
}
