use crate::local::paths::{
    SERVER_RESOURCE_DIR, ServerPlatform, extractor_binary_name, join_platform_path,
    server_binary_name,
};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const DEV_BINARY_ENV: &str = "POPH_BINARY";

pub const DEV_BINARY_DIR_ENV: &str = "POPH_SERVER_BIN_DIR";

pub const DEV_EXTRACTOR_ENV: &str = "POPH_EXTRACTOR_BINARY";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BinarySource {
    Packaged,
    Dev,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedBinaries {
    pub poph: String,
    pub extractor: Option<String>,
    pub source: BinarySource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BinaryResolution {
    Ok {
        binaries: ResolvedBinaries,
        missing: Vec<String>,
    },
    MissingBinary {
        message: String,
        missing: Vec<String>,
    },
}

impl BinaryResolution {
    pub fn code(&self) -> Option<&'static str> {
        match self {
            BinaryResolution::Ok { .. } => None,
            BinaryResolution::MissingBinary { .. } => Some("missing_binary"),
        }
    }

    pub fn missing(&self) -> &[String] {
        match self {
            BinaryResolution::Ok { missing, .. } => missing,
            BinaryResolution::MissingBinary { missing, .. } => missing,
        }
    }
}

pub struct ResolveBinariesInput<'a> {
    pub platform: ServerPlatform,
    pub is_packaged: bool,
    pub resources_path: Option<&'a str>,
    pub env: &'a dyn Fn(&str) -> Option<String>,
    pub dev_binary_dir: Option<&'a str>,
    pub exists: &'a dyn Fn(&str) -> bool,
}

fn non_empty(value: Option<String>) -> Option<String> {
    let raw = value?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn parent_dir(platform: ServerPlatform, path: &str) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    match trimmed.rfind(['/', '\\']) {
        Some(index) => trimmed[..index].to_string(),
        None => {
            let _ = platform;
            trimmed.to_string()
        }
    }
}

fn missing_result(missing: Vec<String>) -> BinaryResolution {
    BinaryResolution::MissingBinary {
        message: format!("missing server binary: {}", missing.join(", ")),
        missing,
    }
}

pub fn resolve_server_binaries(input: &ResolveBinariesInput<'_>) -> BinaryResolution {
    let platform = input.platform;
    if input.is_packaged {
        let resources_path = non_empty(input.resources_path.map(|v| v.to_string()));
        let resources_path = match resources_path {
            Some(value) => value,
            None => {
                return BinaryResolution::MissingBinary {
                    message: "resources path is unavailable".to_string(),
                    missing: Vec::new(),
                };
            }
        };
        let base = join_platform_path(platform, &[&resources_path, SERVER_RESOURCE_DIR]);
        let poph = join_platform_path(platform, &[&base, &server_binary_name(platform)]);
        let extractor = join_platform_path(platform, &[&base, &extractor_binary_name(platform)]);
        let mut missing: Vec<String> = Vec::new();
        if !(input.exists)(&poph) {
            missing.push(poph.clone());
        }
        if !(input.exists)(&extractor) {
            missing.push(extractor.clone());
        }
        if !missing.is_empty() {
            return missing_result(missing);
        }
        return BinaryResolution::Ok {
            binaries: ResolvedBinaries {
                poph,
                extractor: Some(extractor),
                source: BinarySource::Packaged,
            },
            missing: Vec::new(),
        };
    }
    let env_binary = non_empty((input.env)(DEV_BINARY_ENV));
    let env_dir = non_empty((input.env)(DEV_BINARY_DIR_ENV));
    let input_dir = non_empty(input.dev_binary_dir.map(|v| v.to_string()));
    let poph: Option<String> = if let Some(value) = env_binary {
        Some(value)
    } else {
        env_dir.or(input_dir).map(|directory| {
            join_platform_path(platform, &[&directory, &server_binary_name(platform)])
        })
    };
    let poph = match poph {
        Some(value) => value,
        None => {
            return BinaryResolution::MissingBinary {
                message: format!(
                    "server binary is not configured: set {DEV_BINARY_ENV} or {DEV_BINARY_DIR_ENV}"
                ),
                missing: Vec::new(),
            };
        }
    };
    let mut missing: Vec<String> = Vec::new();
    if !(input.exists)(&poph) {
        missing.push(poph.clone());
    }
    let env_extractor = non_empty((input.env)(DEV_EXTRACTOR_ENV));
    let extractor = match &env_extractor {
        Some(value) => value.clone(),
        None => join_platform_path(
            platform,
            &[
                &parent_dir(platform, &poph),
                &extractor_binary_name(platform),
            ],
        ),
    };
    let mut resolved_extractor: Option<String> = Some(extractor.clone());
    if !(input.exists)(&extractor) {
        if env_extractor.is_some() {
            missing.push(extractor.clone());
        }
        resolved_extractor = None;
    }
    if !missing.is_empty() {
        return missing_result(missing);
    }
    BinaryResolution::Ok {
        binaries: ResolvedBinaries {
            poph,
            extractor: resolved_extractor,
            source: BinarySource::Dev,
        },
        missing: Vec::new(),
    }
}

pub fn path_exists(value: &str) -> bool {
    Path::new(value).exists()
}
