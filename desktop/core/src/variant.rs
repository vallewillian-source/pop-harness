use crate::product::ProductProfile;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const VARIANT_JSON: &str = "{\"nameSuffix\":\" (Tauri)\",\"executableSuffix\":\"-tauri\",\"identifierSuffix\":\".tauri\",\"dataDirSuffix\":\"-tauri\"}";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Variant {
    #[serde(rename = "nameSuffix")]
    pub name_suffix: String,
    #[serde(rename = "executableSuffix")]
    pub executable_suffix: String,
    #[serde(rename = "identifierSuffix")]
    pub identifier_suffix: String,
    #[serde(rename = "dataDirSuffix")]
    pub data_dir_suffix: String,
}

impl Variant {
    pub fn desktop_tauri() -> Self {
        Self {
            name_suffix: " (Tauri)".to_string(),
            executable_suffix: "-tauri".to_string(),
            identifier_suffix: ".tauri".to_string(),
            data_dir_suffix: "-tauri".to_string(),
        }
    }

    pub fn parse(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }

    pub fn product_name(&self, profile: &ProductProfile) -> String {
        format!("{}{}", profile.product_name, self.name_suffix)
    }

    pub fn executable_name(&self, profile: &ProductProfile) -> String {
        format!("{}{}", profile.executable_name, self.executable_suffix)
    }

    pub fn identifier(&self, profile: &ProductProfile) -> String {
        format!("{}{}", profile.app_id, self.identifier_suffix)
    }

    pub fn data_dir_name(&self, profile: &ProductProfile) -> String {
        format!("{}{}", profile.executable_name, self.data_dir_suffix)
    }

    pub fn desktop_file_name(&self, profile: &ProductProfile) -> String {
        format!("{}.desktop", self.executable_name(profile))
    }

    pub fn derived_profile(&self, profile: &ProductProfile) -> ProductProfile {
        let mut derived = profile.clone();
        derived.product_name = self.product_name(profile);
        derived.executable_name = self.executable_name(profile);
        derived.app_id = self.identifier(profile);
        derived
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlagValue {
    pub present: bool,
    pub value: Option<String>,
}

pub fn parse_flag_value(argv: &[String], flag: &str) -> FlagValue {
    let prefix = format!("{flag}=");
    for (index, token) in argv.iter().enumerate() {
        if token == flag {
            let next = argv.get(index + 1);
            match next {
                None => {
                    return FlagValue {
                        present: true,
                        value: None,
                    };
                }
                Some(value) if value.starts_with("--") => {
                    return FlagValue {
                        present: true,
                        value: None,
                    };
                }
                Some(value) => {
                    return FlagValue {
                        present: true,
                        value: Some(value.clone()),
                    };
                }
            }
        }
        if let Some(value) = token.strip_prefix(&prefix) {
            return FlagValue {
                present: true,
                value: Some(value.to_string()),
            };
        }
    }
    FlagValue {
        present: false,
        value: None,
    }
}

fn parse_pop_dir_arg(argv: &[String], flag: &str) -> Option<PathBuf> {
    let parsed = parse_flag_value(argv, flag);
    if !parsed.present {
        return None;
    }
    let value = parsed.value?;
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    Some(crate::product::absolute_path(std::path::Path::new(trimmed)))
}

pub fn parse_pop_user_data_arg(argv: &[String]) -> Option<PathBuf> {
    parse_pop_dir_arg(argv, "--pop-user-data")
}

pub fn parse_pop_server_data_arg(argv: &[String]) -> Option<PathBuf> {
    parse_pop_dir_arg(argv, "--pop-server-data")
}

pub fn parse_pop_product_arg(argv: &[String]) -> Option<PathBuf> {
    let parsed = parse_flag_value(argv, "--pop-product");
    if !parsed.present {
        return None;
    }
    let value = parsed.value?;
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    Some(crate::product::absolute_path(std::path::Path::new(trimmed)))
}
