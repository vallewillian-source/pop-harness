use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Locale {
    #[serde(rename = "en-US")]
    EnUs,
    #[serde(rename = "pt-BR")]
    PtBr,
}

impl Locale {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::EnUs => "en-US",
            Self::PtBr => "pt-BR",
        }
    }
}

impl fmt::Display for Locale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

pub fn resolve_locale(raw: &str) -> Locale {
    if raw.trim().to_lowercase().starts_with("pt") {
        Locale::PtBr
    } else {
        Locale::EnUs
    }
}

pub fn detect_locale(lookup: &dyn Fn(&str) -> Option<String>, os_locale: Option<&str>) -> Locale {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"] {
        if let Some(value) = lookup(key) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return resolve_locale(trimmed);
            }
        }
    }
    if let Some(value) = os_locale {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return resolve_locale(trimmed);
        }
    }
    Locale::EnUs
}

pub fn system_locale() -> Locale {
    detect_locale(
        &|name| std::env::var(name).ok(),
        sys_locale::get_locale().as_deref(),
    )
}
