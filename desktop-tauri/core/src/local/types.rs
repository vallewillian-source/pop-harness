use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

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

pub fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

pub fn now_iso_timestamp() -> String {
    format_iso_timestamp(now_epoch_ms())
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let shifted = days + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = (shifted - era * 146_097) as u64;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era as i64 + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_prime + 2) / 5 + 1) as u32;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    } as u32;
    let adjusted_year = if month <= 2 { year + 1 } else { year };
    (adjusted_year, month, day)
}

pub fn format_iso_timestamp(epoch_ms: u64) -> String {
    let millis = epoch_ms % 1000;
    let total_seconds = epoch_ms / 1000;
    let days = (total_seconds / 86_400) as i64;
    let seconds_of_day = total_seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    let hour = seconds_of_day / 3600;
    let minute = (seconds_of_day % 3600) / 60;
    let second = seconds_of_day % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}
