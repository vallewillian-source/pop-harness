use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use url::Url;

pub const PRODUCT_PROFILE_SCHEMA: u32 = 1;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "mode", rename_all = "lowercase")]
pub enum ProductServerConfig {
    Prompt {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        local: Option<bool>,
    },
    Fixed {
        url: String,
    },
}

impl ProductServerConfig {
    pub fn mode(&self) -> &'static str {
        match self {
            Self::Prompt { .. } => "prompt",
            Self::Fixed { .. } => "fixed",
        }
    }

    pub fn is_prompt(&self) -> bool {
        matches!(self, Self::Prompt { .. })
    }

    pub fn is_fixed(&self) -> bool {
        matches!(self, Self::Fixed { .. })
    }

    pub fn local_enabled(&self) -> bool {
        matches!(self, Self::Prompt { local: Some(true) })
    }

    pub fn fixed_url(&self) -> Option<&str> {
        match self {
            Self::Fixed { url } => Some(url),
            Self::Prompt { .. } => None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ProductProfile {
    pub schema: u32,
    pub id: String,
    #[serde(rename = "appId")]
    pub app_id: String,
    #[serde(rename = "productName")]
    pub product_name: String,
    #[serde(rename = "executableName")]
    pub executable_name: String,
    pub description: String,
    #[serde(rename = "linuxCategory")]
    pub linux_category: String,
    pub server: ProductServerConfig,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProductProfileErrorCode {
    NotObject,
    UnknownKey,
    MissingKey,
    InvalidSchema,
    InvalidId,
    InvalidAppId,
    InvalidProductName,
    InvalidExecutableName,
    InvalidDescription,
    InvalidLinuxCategory,
    InvalidServer,
    InvalidServerMode,
    UnknownServerKey,
    MissingServerUrl,
    InvalidServerUrl,
    InvalidServerLocal,
}

impl ProductProfileErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotObject => "not_object",
            Self::UnknownKey => "unknown_key",
            Self::MissingKey => "missing_key",
            Self::InvalidSchema => "invalid_schema",
            Self::InvalidId => "invalid_id",
            Self::InvalidAppId => "invalid_app_id",
            Self::InvalidProductName => "invalid_product_name",
            Self::InvalidExecutableName => "invalid_executable_name",
            Self::InvalidDescription => "invalid_description",
            Self::InvalidLinuxCategory => "invalid_linux_category",
            Self::InvalidServer => "invalid_server",
            Self::InvalidServerMode => "invalid_server_mode",
            Self::UnknownServerKey => "unknown_server_key",
            Self::MissingServerUrl => "missing_server_url",
            Self::InvalidServerUrl => "invalid_server_url",
            Self::InvalidServerLocal => "invalid_server_local",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProductProfileError {
    pub code: ProductProfileErrorCode,
    pub field: String,
    pub message: String,
}

pub type ProductProfileValidation = Result<ProductProfile, Vec<ProductProfileError>>;

const ROOT_KEYS: [&str; 8] = [
    "schema",
    "id",
    "appId",
    "productName",
    "executableName",
    "description",
    "linuxCategory",
    "server",
];

fn is_valid_id(value: &str) -> bool {
    if value.is_empty() {
        return false;
    }
    value.split('-').all(|part| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    })
}

fn is_valid_app_id_segment(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    if bytes.is_empty() || !bytes[0].is_ascii_alphabetic() {
        return false;
    }
    if bytes.len() == 1 {
        return true;
    }
    if !bytes[bytes.len() - 1].is_ascii_alphanumeric() {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
}

fn is_valid_app_id(value: &str) -> bool {
    let segments: Vec<&str> = value.split('.').collect();
    segments.len() >= 2
        && segments
            .iter()
            .all(|segment| is_valid_app_id_segment(segment))
}

fn is_valid_executable_name(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub fn is_http_origin(value: &str) -> bool {
    if value.is_empty() || value != value.trim() {
        return false;
    }
    if value.contains('?') || value.contains('#') {
        return false;
    }
    let Ok(parsed) = Url::parse(value) else {
        return false;
    };
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    if host.is_empty() {
        return false;
    }
    value == parsed.origin().ascii_serialization()
}

fn is_schema_one(value: &Value) -> bool {
    if let Some(number) = value.as_u64() {
        return number == 1;
    }
    if let Some(number) = value.as_i64() {
        return number == 1;
    }
    if let Some(number) = value.as_f64() {
        return number.is_finite() && number == 1.0;
    }
    false
}

fn error(code: ProductProfileErrorCode, field: &str, message: String) -> ProductProfileError {
    ProductProfileError {
        code,
        field: field.to_string(),
        message,
    }
}

fn validate_server(
    value: &Value,
    errors: &mut Vec<ProductProfileError>,
) -> Option<ProductServerConfig> {
    let Some(record) = value.as_object() else {
        errors.push(error(
            ProductProfileErrorCode::InvalidServer,
            "server",
            "server must be an object".to_string(),
        ));
        return None;
    };
    let mode_value = record.get("mode");
    let mode = mode_value.and_then(|v| v.as_str());
    if mode != Some("prompt") && mode != Some("fixed") {
        errors.push(error(
            ProductProfileErrorCode::InvalidServerMode,
            "server.mode",
            "server.mode must be \"prompt\" or \"fixed\"".to_string(),
        ));
        let mut keys: Vec<&String> = record.keys().collect();
        keys.sort();
        for key in keys {
            if key.as_str() != "mode" {
                errors.push(error(
                    ProductProfileErrorCode::UnknownServerKey,
                    &format!("server.{key}"),
                    format!("unknown server key: {key}"),
                ));
            }
        }
        return None;
    }
    let mode_str = mode.unwrap_or_default();
    let allowed: &[&str] = if mode_str == "prompt" {
        &["mode", "local"]
    } else {
        &["mode", "url"]
    };
    let mut keys: Vec<&String> = record.keys().collect();
    keys.sort();
    for key in keys {
        if !allowed.contains(&key.as_str()) {
            errors.push(error(
                ProductProfileErrorCode::UnknownServerKey,
                &format!("server.{key}"),
                format!("unknown server key: {key}"),
            ));
        }
    }
    if mode_str == "prompt" {
        if let Some(local) = record.get("local")
            && !local.is_boolean()
        {
            errors.push(error(
                ProductProfileErrorCode::InvalidServerLocal,
                "server.local",
                "server.local must be a boolean".to_string(),
            ));
            return None;
        }
        let local = record.get("local").and_then(|v| v.as_bool());
        return Some(ProductServerConfig::Prompt { local });
    }
    match record.get("url") {
        None => {
            errors.push(error(
                ProductProfileErrorCode::MissingServerUrl,
                "server.url",
                "fixed server requires a url".to_string(),
            ));
            None
        }
        Some(url_value) => {
            let Some(url) = url_value.as_str() else {
                errors.push(error(
                    ProductProfileErrorCode::InvalidServerUrl,
                    "server.url",
                    "server.url must be an http(s) origin without path, query, fragment or credentials".to_string(),
                ));
                return None;
            };
            if !is_http_origin(url) {
                errors.push(error(
                    ProductProfileErrorCode::InvalidServerUrl,
                    "server.url",
                    "server.url must be an http(s) origin without path, query, fragment or credentials".to_string(),
                ));
                return None;
            }
            Some(ProductServerConfig::Fixed {
                url: url.to_string(),
            })
        }
    }
}

pub fn validate_product_profile(input: &Value) -> ProductProfileValidation {
    let Some(record) = input.as_object() else {
        return Err(vec![error(
            ProductProfileErrorCode::NotObject,
            "",
            "product profile must be a JSON object".to_string(),
        )]);
    };
    let mut errors: Vec<ProductProfileError> = Vec::new();
    let mut keys: Vec<&String> = record.keys().collect();
    keys.sort();
    for key in keys {
        if !ROOT_KEYS.contains(&key.as_str()) {
            errors.push(error(
                ProductProfileErrorCode::UnknownKey,
                key,
                format!("unknown key: {key}"),
            ));
        }
    }
    let require = |key: &str, errors: &mut Vec<ProductProfileError>| -> bool {
        if !record.contains_key(key) {
            errors.push(error(
                ProductProfileErrorCode::MissingKey,
                key,
                format!("missing required key: {key}"),
            ));
            false
        } else {
            true
        }
    };
    let mut server_config: Option<ProductServerConfig> = None;
    if require("schema", &mut errors)
        && let Some(value) = record.get("schema")
        && !is_schema_one(value)
    {
        errors.push(error(
            ProductProfileErrorCode::InvalidSchema,
            "schema",
            "schema must be 1".to_string(),
        ));
    }
    if require("id", &mut errors) {
        let valid = record
            .get("id")
            .and_then(|v| v.as_str())
            .is_some_and(is_valid_id);
        if !valid {
            errors.push(error(
                ProductProfileErrorCode::InvalidId,
                "id",
                "id must be kebab-case".to_string(),
            ));
        }
    }
    if require("appId", &mut errors) {
        let valid = record
            .get("appId")
            .and_then(|v| v.as_str())
            .is_some_and(is_valid_app_id);
        if !valid {
            errors.push(error(
                ProductProfileErrorCode::InvalidAppId,
                "appId",
                "appId must be reverse-DNS".to_string(),
            ));
        }
    }
    if require("productName", &mut errors) {
        let valid = record
            .get("productName")
            .and_then(|v| v.as_str())
            .is_some_and(|v| !v.trim().is_empty());
        if !valid {
            errors.push(error(
                ProductProfileErrorCode::InvalidProductName,
                "productName",
                "productName must be a non-empty string".to_string(),
            ));
        }
    }
    if require("executableName", &mut errors) {
        let valid = record
            .get("executableName")
            .and_then(|v| v.as_str())
            .is_some_and(is_valid_executable_name);
        if !valid {
            errors.push(error(
                ProductProfileErrorCode::InvalidExecutableName,
                "executableName",
                "executableName must match [a-z0-9-]+".to_string(),
            ));
        }
    }
    if require("description", &mut errors) {
        let valid = record.get("description").is_some_and(|v| v.is_string());
        if !valid {
            errors.push(error(
                ProductProfileErrorCode::InvalidDescription,
                "description",
                "description must be a string".to_string(),
            ));
        }
    }
    if require("linuxCategory", &mut errors) {
        let valid = record.get("linuxCategory").is_some_and(|v| v.is_string());
        if !valid {
            errors.push(error(
                ProductProfileErrorCode::InvalidLinuxCategory,
                "linuxCategory",
                "linuxCategory must be a string".to_string(),
            ));
        }
    }
    if require("server", &mut errors)
        && let Some(server_value) = record.get("server")
    {
        server_config = validate_server(server_value, &mut errors);
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let Some(server) = server_config else {
        return Err(vec![error(
            ProductProfileErrorCode::InvalidServer,
            "server",
            "server must be an object".to_string(),
        )]);
    };
    Ok(ProductProfile {
        schema: PRODUCT_PROFILE_SCHEMA,
        id: record
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        app_id: record
            .get("appId")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        product_name: record
            .get("productName")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        executable_name: record
            .get("executableName")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        description: record
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        linux_category: record
            .get("linuxCategory")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        server,
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProductPathErrorCode {
    MissingProductDir,
    MissingProductArg,
    EmptyProductDir,
}

impl ProductPathErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MissingProductDir => "missing_product_dir",
            Self::MissingProductArg => "missing_product_arg",
            Self::EmptyProductDir => "empty_product_dir",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProductPathError {
    pub code: ProductPathErrorCode,
    pub message: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedProductPath {
    pub path: PathBuf,
    pub profile_dir: PathBuf,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProductLoadErrorCode {
    MissingProductDir,
    MissingProductArg,
    EmptyProductDir,
    Unreadable,
    InvalidJson,
    InvalidProfile,
}

impl ProductLoadErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MissingProductDir => "missing_product_dir",
            Self::MissingProductArg => "missing_product_arg",
            Self::EmptyProductDir => "empty_product_dir",
            Self::Unreadable => "unreadable",
            Self::InvalidJson => "invalid_json",
            Self::InvalidProfile => "invalid_profile",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProductLoadError {
    pub code: ProductLoadErrorCode,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LoadedProductProfile {
    pub profile: ProductProfile,
    pub profile_dir: PathBuf,
    pub source_path: PathBuf,
}

pub fn resolve_product_path(
    argv: &[String],
    is_packaged: bool,
    resources_path: &Path,
) -> Result<ResolvedProductPath, ProductPathError> {
    if is_packaged {
        return Ok(ResolvedProductPath {
            path: resources_path.join("product.json"),
            profile_dir: resources_path.to_path_buf(),
        });
    }
    let parsed = crate::variant::parse_flag_value(argv, "--pop-product");
    if !parsed.present {
        return Err(ProductPathError {
            code: ProductPathErrorCode::MissingProductArg,
            message: "The --pop-product <dir> argument is required when running from source."
                .to_string(),
        });
    }
    let value = match parsed.value {
        Some(value) if !value.trim().is_empty() => value,
        _ => {
            return Err(ProductPathError {
                code: ProductPathErrorCode::EmptyProductDir,
                message: "The --pop-product argument needs a directory that contains product.json."
                    .to_string(),
            });
        }
    };
    let profile_dir = absolute_path(Path::new(&value));
    Ok(ResolvedProductPath {
        path: profile_dir.join("product.json"),
        profile_dir,
    })
}

pub fn absolute_path(path: &Path) -> PathBuf {
    if path.is_absolute() {
        return path.to_path_buf();
    }
    match std::env::current_dir() {
        Ok(root) => root.join(path),
        Err(_) => path.to_path_buf(),
    }
}

pub fn load_product_profile_at_path(path: &Path) -> Result<LoadedProductProfile, ProductLoadError> {
    let raw = match fs::read_to_string(path) {
        Ok(value) => value,
        Err(error) => {
            return Err(ProductLoadError {
                code: ProductLoadErrorCode::Unreadable,
                message: format!(
                    "Could not read the product profile at {}: {}",
                    path.display(),
                    error
                ),
            });
        }
    };
    let parsed: Value = match serde_json::from_str(&raw) {
        Ok(value) => value,
        Err(_) => {
            return Err(ProductLoadError {
                code: ProductLoadErrorCode::InvalidJson,
                message: format!(
                    "The product profile at {} is not valid JSON.",
                    path.display()
                ),
            });
        }
    };
    match validate_product_profile(&parsed) {
        Ok(profile) => {
            let profile_dir = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
            Ok(LoadedProductProfile {
                profile,
                profile_dir,
                source_path: path.to_path_buf(),
            })
        }
        Err(errors) => {
            let details = errors
                .iter()
                .map(|e| format!("{}: {}", e.field, e.message))
                .collect::<Vec<String>>()
                .join("; ");
            Err(ProductLoadError {
                code: ProductLoadErrorCode::InvalidProfile,
                message: format!(
                    "The product profile at {} is invalid: {}",
                    path.display(),
                    details
                ),
            })
        }
    }
}

pub fn load_product_profile(
    argv: &[String],
    is_packaged: bool,
    resources_path: &Path,
) -> Result<LoadedProductProfile, ProductLoadError> {
    let resolved = match resolve_product_path(argv, is_packaged, resources_path) {
        Ok(value) => value,
        Err(error) => {
            let code = match error.code {
                ProductPathErrorCode::MissingProductDir => ProductLoadErrorCode::MissingProductDir,
                ProductPathErrorCode::MissingProductArg => ProductLoadErrorCode::MissingProductArg,
                ProductPathErrorCode::EmptyProductDir => ProductLoadErrorCode::EmptyProductDir,
            };
            return Err(ProductLoadError {
                code,
                message: error.message,
            });
        }
    };
    load_product_profile_at_path(&resolved.path)
}
