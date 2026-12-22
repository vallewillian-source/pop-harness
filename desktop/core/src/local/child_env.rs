use crate::local::paths::ServerPlatform;
use crate::local::types::{DEFAULT_LLM_KEY_ENV, LocalServerEnv};
use std::fmt;

pub const CHILD_ENV_POSIX_ALLOWLIST: &[&str] =
    &["PATH", "HOME", "TMPDIR", "TMP", "TEMP", "LANG", "LC_ALL"];

pub const CHILD_ENV_WINDOWS_ALLOWLIST: &[&str] = &[
    "PATH",
    "HOME",
    "USERPROFILE",
    "LOCALAPPDATA",
    "APPDATA",
    "TEMP",
    "TMP",
    "LANG",
    "LC_ALL",
    "SystemRoot",
    "windir",
    "PATHEXT",
];

pub const CIPHER_KEY_ENV: &str = "POPH_CIPHER_KEY";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmKeySecret {
    pub env_name: Option<String>,
    pub value: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildEnvSecrets {
    pub cipher_key: String,
    pub llm_key: Option<LlmKeySecret>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChildEnvError {
    MissingCipherKey,
    InvalidLlmKeyEnvName,
    ConflictingLlmKeyEnvName,
}

impl fmt::Display for ChildEnvError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            ChildEnvError::MissingCipherKey => "cipher key is required for the child environment",
            ChildEnvError::InvalidLlmKeyEnvName => "invalid LLM key environment name",
            ChildEnvError::ConflictingLlmKeyEnvName => {
                "LLM key environment name conflicts with the child environment"
            }
        };
        formatter.write_str(message)
    }
}

impl std::error::Error for ChildEnvError {}

pub fn allowed_child_env_names(platform: ServerPlatform) -> &'static [&'static str] {
    match platform {
        ServerPlatform::Windows => CHILD_ENV_WINDOWS_ALLOWLIST,
        _ => CHILD_ENV_POSIX_ALLOWLIST,
    }
}

fn is_valid_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

pub fn build_child_env(
    parent_env: &LocalServerEnv,
    platform: ServerPlatform,
    secrets: &ChildEnvSecrets,
) -> Result<LocalServerEnv, ChildEnvError> {
    let allowlist = allowed_child_env_names(platform);
    let mut env: LocalServerEnv = LocalServerEnv::new();
    for name in allowlist {
        if let Some(value) = parent_env.get(*name)
            && !value.is_empty()
        {
            env.insert((*name).to_string(), value.clone());
        }
    }
    if secrets.cipher_key.is_empty() {
        return Err(ChildEnvError::MissingCipherKey);
    }
    env.insert(CIPHER_KEY_ENV.to_string(), secrets.cipher_key.clone());
    if let Some(llm_key) = &secrets.llm_key {
        let env_name = match llm_key.env_name.as_deref() {
            Some(raw) if !raw.trim().is_empty() => raw.trim().to_string(),
            _ => DEFAULT_LLM_KEY_ENV.to_string(),
        };
        if !is_valid_env_name(&env_name) {
            return Err(ChildEnvError::InvalidLlmKeyEnvName);
        }
        if allowlist.contains(&env_name.as_str()) || env_name == CIPHER_KEY_ENV {
            return Err(ChildEnvError::ConflictingLlmKeyEnvName);
        }
        if let Some(value) = &llm_key.value
            && !value.is_empty()
        {
            env.insert(env_name, value.clone());
        }
    }
    Ok(env)
}
