use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const DEFAULT_LLM_KEY_ENV: &str = "POPH_DESKTOP_LLM_KEY";

pub const DEFAULT_GLOBAL_TOKEN_LABEL: &str = "desktop";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[derive(Default)]
pub enum LocalServerStatus {
    #[default]
    Stopped,
    Starting,
    Running,
    Restarting,
    Failed,
}

impl LocalServerStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            LocalServerStatus::Stopped => "stopped",
            LocalServerStatus::Starting => "starting",
            LocalServerStatus::Running => "running",
            LocalServerStatus::Restarting => "restarting",
            LocalServerStatus::Failed => "failed",
        }
    }

    pub fn from_name(value: &str) -> Option<Self> {
        match value {
            "stopped" => Some(LocalServerStatus::Stopped),
            "starting" => Some(LocalServerStatus::Starting),
            "running" => Some(LocalServerStatus::Running),
            "restarting" => Some(LocalServerStatus::Restarting),
            "failed" => Some(LocalServerStatus::Failed),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProvisionStepId {
    Check,
    Config,
    Migrate,
    Model,
    Token,
    Organization,
}

impl ProvisionStepId {
    pub fn as_str(self) -> &'static str {
        match self {
            ProvisionStepId::Check => "check",
            ProvisionStepId::Config => "config",
            ProvisionStepId::Migrate => "migrate",
            ProvisionStepId::Model => "model",
            ProvisionStepId::Token => "token",
            ProvisionStepId::Organization => "organization",
        }
    }

    pub fn from_name(value: &str) -> Option<Self> {
        match value {
            "check" => Some(ProvisionStepId::Check),
            "config" => Some(ProvisionStepId::Config),
            "migrate" => Some(ProvisionStepId::Migrate),
            "model" => Some(ProvisionStepId::Model),
            "token" => Some(ProvisionStepId::Token),
            "organization" => Some(ProvisionStepId::Organization),
            _ => None,
        }
    }
}

pub const PROVISION_STEP_IDS: [ProvisionStepId; 6] = [
    ProvisionStepId::Check,
    ProvisionStepId::Config,
    ProvisionStepId::Migrate,
    ProvisionStepId::Model,
    ProvisionStepId::Token,
    ProvisionStepId::Organization,
];

pub fn canonical_steps(steps: &[ProvisionStepId]) -> Vec<ProvisionStepId> {
    PROVISION_STEP_IDS
        .into_iter()
        .filter(|step| steps.contains(step))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalServerState {
    pub status: LocalServerStatus,
    pub port: Option<u32>,
    pub version: Option<String>,
    pub last_error: Option<String>,
    pub updated_at: Option<String>,
    pub completed_steps: Vec<ProvisionStepId>,
}

impl LocalServerState {
    pub fn empty() -> Self {
        LocalServerState {
            status: LocalServerStatus::Stopped,
            port: None,
            version: None,
            last_error: None,
            updated_at: None,
            completed_steps: Vec::new(),
        }
    }

    pub fn canonical(mut self) -> Self {
        self.completed_steps = canonical_steps(&self.completed_steps);
        self
    }
}

impl Default for LocalServerState {
    fn default() -> Self {
        LocalServerState::empty()
    }
}

pub fn empty_local_server_state() -> LocalServerState {
    LocalServerState::empty()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmProviderInput {
    pub url_base: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_env: Option<String>,
}

pub type LocalServerEnv = BTreeMap<String, String>;
