use crate::local::private_fs::{self, PRIVATE_DIR_MODE, PRIVATE_FILE_MODE};
use aes_gcm::aead::array::Array;
use aes_gcm::aead::consts::U12;
use aes_gcm::{Aes256Gcm, Key, KeyInit, Nonce, aead::Aead};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

pub const SECRETS_SCHEMA: u32 = 1;
pub const SECRETS_BACKEND_SECRET_SERVICE: &str = "secret_service";
pub const SECRETS_BACKEND_FILE: &str = "file_0600";
pub const SECRETS_BACKEND_SAFE_STORAGE: &str = "safe_storage";
pub const CIPHER_KEY_BYTES: usize = 32;
pub const SECRETS_FILE_MODE: u32 = PRIVATE_FILE_MODE;
pub const SECRETS_DIR_MODE: u32 = PRIVATE_DIR_MODE;
pub const SECRETS_REDACTED: &str = "[hidden]";
pub const DEFAULT_KEYRING_SERVICE: &str = "pop-harness";
pub const DEFAULT_KEYRING_ACCOUNT: &str = "secrets-key";

const KEY_MATERIAL_BYTES: usize = 32;
const NONCE_BYTES: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SecretsBackend {
    #[serde(rename = "secret_service")]
    SecretService,
    #[serde(rename = "file_0600")]
    File0600,
}

impl SecretsBackend {
    pub fn as_str(self) -> &'static str {
        match self {
            SecretsBackend::SecretService => SECRETS_BACKEND_SECRET_SERVICE,
            SecretsBackend::File0600 => SECRETS_BACKEND_FILE,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretsRecord {
    pub cipher_key: String,
    #[serde(default)]
    pub llm_key: Option<String>,
    #[serde(default)]
    pub admin_token: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SecretsPatch {
    pub llm_key: Option<Option<String>>,
    pub admin_token: Option<Option<String>>,
}

impl SecretsPatch {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_llm_key(mut self, value: Option<&str>) -> Self {
        self.llm_key = Some(value.map(str::to_string));
        self
    }

    pub fn with_admin_token(mut self, value: Option<&str>) -> Self {
        self.admin_token = Some(value.map(str::to_string));
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretsErrorCode {
    SecretsMissing,
    SecretsUnreadable,
    InvalidSecrets,
    WriteFailed,
    LegacySafeStorage,
}

impl SecretsErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            SecretsErrorCode::SecretsMissing => "secrets_missing",
            SecretsErrorCode::SecretsUnreadable => "secrets_unreadable",
            SecretsErrorCode::InvalidSecrets => "invalid_secrets",
            SecretsErrorCode::WriteFailed => "write_failed",
            SecretsErrorCode::LegacySafeStorage => "legacy_safe_storage",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretsError {
    pub code: SecretsErrorCode,
    pub message: String,
}

impl SecretsError {
    fn new(code: SecretsErrorCode, message: &str) -> Self {
        Self {
            code,
            message: message.to_string(),
        }
    }

    fn missing() -> Self {
        Self::new(
            SecretsErrorCode::SecretsMissing,
            "secrets.bin does not exist",
        )
    }

    fn unreadable() -> Self {
        Self::new(
            SecretsErrorCode::SecretsUnreadable,
            "secrets.bin could not be decrypted",
        )
    }

    fn read_failed() -> Self {
        Self::new(
            SecretsErrorCode::SecretsUnreadable,
            "secrets.bin could not be read",
        )
    }

    fn invalid() -> Self {
        Self::new(
            SecretsErrorCode::InvalidSecrets,
            "secrets.bin has an invalid format",
        )
    }

    fn write_failed() -> Self {
        Self::new(
            SecretsErrorCode::WriteFailed,
            "secrets.bin could not be written",
        )
    }

    fn legacy_safe_storage() -> Self {
        Self::new(
            SecretsErrorCode::LegacySafeStorage,
            "secrets.bin was stored with Electron safeStorage in version 0.3 and cannot be read by this version; start a new local setup; the existing file was left unchanged",
        )
    }
}

impl fmt::Display for SecretsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for SecretsError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretsLoaded {
    pub record: SecretsRecord,
    pub backend: SecretsBackend,
    pub fallback_notice: bool,
    pub fallback_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretsEnsure {
    pub created: bool,
    pub record: SecretsRecord,
    pub backend: SecretsBackend,
    pub fallback_notice: bool,
    pub fallback_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretsSave {
    pub backend: SecretsBackend,
    pub fallback_notice: bool,
    pub fallback_reason: Option<String>,
}

pub type SecretsLoadResult = Result<SecretsLoaded, SecretsError>;
pub type SecretsEnsureResult = Result<SecretsEnsure, SecretsError>;
pub type SecretsSaveResult = Result<SecretsSave, SecretsError>;
pub type SecretsUpdateResult = Result<SecretsLoaded, SecretsError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyringError {
    pub message: String,
}

impl KeyringError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for KeyringError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for KeyringError {}

pub trait KeyringBackend: Send + Sync {
    fn is_available(&self, service: &str, account: &str) -> Result<bool, KeyringError>;
    fn get(&self, service: &str, account: &str) -> Result<Option<String>, KeyringError>;
    fn set(&self, service: &str, account: &str, value: &str) -> Result<(), KeyringError>;
    fn delete(&self, service: &str, account: &str) -> Result<(), KeyringError>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SecretServiceKeyring;

impl KeyringBackend for SecretServiceKeyring {
    fn is_available(&self, service: &str, account: &str) -> Result<bool, KeyringError> {
        let entry = keyring::Entry::new(service, account).map_err(map_keyring_error)?;
        match entry.get_password() {
            Ok(_) => Ok(true),
            Err(keyring::Error::NoEntry) => Ok(true),
            Err(error) => Err(map_keyring_error(error)),
        }
    }

    fn get(&self, service: &str, account: &str) -> Result<Option<String>, KeyringError> {
        let entry = keyring::Entry::new(service, account).map_err(map_keyring_error)?;
        match entry.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(map_keyring_error(error)),
        }
    }

    fn set(&self, service: &str, account: &str, value: &str) -> Result<(), KeyringError> {
        let entry = keyring::Entry::new(service, account).map_err(map_keyring_error)?;
        entry.set_password(value).map_err(map_keyring_error)
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), KeyringError> {
        let entry = keyring::Entry::new(service, account).map_err(map_keyring_error)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(map_keyring_error(error)),
        }
    }
}

fn map_keyring_error(error: keyring::Error) -> KeyringError {
    KeyringError::new(error.to_string())
}

#[derive(Debug)]
struct MemoryKeyringState {
    entries: HashMap<(String, String), String>,
    available: bool,
    probe_error: Option<String>,
    get_error: Option<String>,
    set_error: Option<String>,
    delete_error: Option<String>,
}

impl Default for MemoryKeyringState {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            available: true,
            probe_error: None,
            get_error: None,
            set_error: None,
            delete_error: None,
        }
    }
}

#[derive(Debug)]
pub struct MemoryKeyring {
    state: Mutex<MemoryKeyringState>,
}

impl Default for MemoryKeyring {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryKeyring {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(MemoryKeyringState::default()),
        }
    }

    pub fn unavailable() -> Self {
        let keyring = Self::new();
        keyring.set_available(false);
        keyring
    }

    pub fn set_available(&self, available: bool) {
        self.state.lock().expect("memory keyring lock").available = available;
    }

    pub fn set_probe_error(&self, message: Option<&str>) {
        self.state.lock().expect("memory keyring lock").probe_error = message.map(str::to_string);
    }

    pub fn set_get_error(&self, message: Option<&str>) {
        self.state.lock().expect("memory keyring lock").get_error = message.map(str::to_string);
    }

    pub fn set_set_error(&self, message: Option<&str>) {
        self.state.lock().expect("memory keyring lock").set_error = message.map(str::to_string);
    }

    pub fn set_delete_error(&self, message: Option<&str>) {
        self.state.lock().expect("memory keyring lock").delete_error = message.map(str::to_string);
    }

    pub fn insert(&self, service: &str, account: &str, value: &str) {
        self.state
            .lock()
            .expect("memory keyring lock")
            .entries
            .insert(
                (service.to_string(), account.to_string()),
                value.to_string(),
            );
    }

    pub fn get_stored(&self, service: &str, account: &str) -> Option<String> {
        self.state
            .lock()
            .expect("memory keyring lock")
            .entries
            .get(&(service.to_string(), account.to_string()))
            .cloned()
    }
}

impl KeyringBackend for MemoryKeyring {
    fn is_available(&self, _service: &str, _account: &str) -> Result<bool, KeyringError> {
        let state = self.state.lock().expect("memory keyring lock");
        if let Some(message) = &state.probe_error {
            return Err(KeyringError::new(message.clone()));
        }
        Ok(state.available)
    }

    fn get(&self, service: &str, account: &str) -> Result<Option<String>, KeyringError> {
        let state = self.state.lock().expect("memory keyring lock");
        if let Some(message) = &state.get_error {
            return Err(KeyringError::new(message.clone()));
        }
        Ok(state
            .entries
            .get(&(service.to_string(), account.to_string()))
            .cloned())
    }

    fn set(&self, service: &str, account: &str, value: &str) -> Result<(), KeyringError> {
        let mut state = self.state.lock().expect("memory keyring lock");
        if let Some(message) = &state.set_error {
            return Err(KeyringError::new(message.clone()));
        }
        if !state.available {
            return Err(KeyringError::new("keyring unavailable"));
        }
        state.entries.insert(
            (service.to_string(), account.to_string()),
            value.to_string(),
        );
        Ok(())
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), KeyringError> {
        let mut state = self.state.lock().expect("memory keyring lock");
        if let Some(message) = &state.delete_error {
            return Err(KeyringError::new(message.clone()));
        }
        state
            .entries
            .remove(&(service.to_string(), account.to_string()));
        Ok(())
    }
}

#[derive(Clone)]
pub struct SecretsOptions {
    pub keyring: Option<Arc<dyn KeyringBackend>>,
    pub service: String,
    pub account: String,
}

impl SecretsOptions {
    pub fn new() -> Self {
        Self {
            keyring: Some(Arc::new(SecretServiceKeyring)),
            service: DEFAULT_KEYRING_SERVICE.to_string(),
            account: DEFAULT_KEYRING_ACCOUNT.to_string(),
        }
    }

    pub fn file_only() -> Self {
        Self {
            keyring: None,
            service: DEFAULT_KEYRING_SERVICE.to_string(),
            account: DEFAULT_KEYRING_ACCOUNT.to_string(),
        }
    }

    pub fn with_keyring(keyring: Arc<dyn KeyringBackend>) -> Self {
        Self {
            keyring: Some(keyring),
            service: DEFAULT_KEYRING_SERVICE.to_string(),
            account: DEFAULT_KEYRING_ACCOUNT.to_string(),
        }
    }

    pub fn with_service(mut self, service: impl Into<String>) -> Self {
        self.service = service.into();
        self
    }

    pub fn with_account(mut self, account: impl Into<String>) -> Self {
        self.account = account.into();
        self
    }
}

impl Default for SecretsOptions {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Serialize)]
struct SecretsEnvelope {
    schema: u32,
    backend: SecretsBackend,
    payload: String,
}

struct ParsedEnvelope {
    backend: SecretsBackend,
    payload: String,
}

pub fn generate_cipher_key() -> String {
    STANDARD.encode(random_bytes(CIPHER_KEY_BYTES))
}

pub fn generate_cipher_key_with(random: &mut dyn FnMut(usize) -> Vec<u8>) -> String {
    STANDARD.encode(random(CIPHER_KEY_BYTES))
}

pub fn is_valid_cipher_key(value: &str) -> bool {
    if value.is_empty() {
        return false;
    }
    match STANDARD.decode(value) {
        Ok(decoded) => decoded.len() == CIPHER_KEY_BYTES && STANDARD.encode(&decoded) == value,
        Err(_) => false,
    }
}

fn resolve_backend_with_notice(options: &SecretsOptions) -> (SecretsBackend, Option<String>) {
    match options.keyring.as_ref() {
        Some(keyring) => match keyring.is_available(&options.service, &options.account) {
            Ok(true) => (SecretsBackend::SecretService, None),
            Ok(false) => (
                SecretsBackend::File0600,
                Some(
                    "the system keyring is unavailable; secrets are stored in a private file instead"
                        .to_string(),
                ),
            ),
            Err(error) => (
                SecretsBackend::File0600,
                Some(format!(
                    "the system keyring probe failed ({error}); secrets are stored in a private file instead"
                )),
            ),
        },
        None => (
            SecretsBackend::File0600,
            Some(
                "secrets are stored in a private file because no keyring backend is configured"
                    .to_string(),
            ),
        ),
    }
}

pub fn resolve_secrets_backend(options: &SecretsOptions) -> SecretsBackend {
    resolve_backend_with_notice(options).0
}

pub fn load_secrets(path: &Path, options: &SecretsOptions) -> SecretsLoadResult {
    let raw = match fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(SecretsError::missing());
        }
        Err(_) => return Err(SecretsError::read_failed()),
    };
    let envelope = parse_envelope(&raw)?;
    let plaintext = match envelope.backend {
        SecretsBackend::SecretService => {
            let keyring = options
                .keyring
                .as_ref()
                .ok_or_else(SecretsError::unreadable)?;
            let key_material = keyring
                .get(&options.service, &options.account)
                .ok()
                .flatten()
                .and_then(|value| decode_key_material(&value))
                .ok_or_else(SecretsError::unreadable)?;
            decrypt_payload(&key_material, &envelope.payload)
                .ok_or_else(SecretsError::unreadable)?
        }
        SecretsBackend::File0600 => {
            let bytes = STANDARD
                .decode(&envelope.payload)
                .map_err(|_| SecretsError::unreadable())?;
            String::from_utf8(bytes).map_err(|_| SecretsError::unreadable())?
        }
    };
    let record = parse_record(&plaintext).ok_or_else(SecretsError::invalid)?;
    let fallback_notice = envelope.backend == SecretsBackend::File0600;
    Ok(SecretsLoaded {
        record,
        backend: envelope.backend,
        fallback_notice,
        fallback_reason: if fallback_notice {
            Some("secrets are stored in a private file instead of the system keyring".to_string())
        } else {
            None
        },
    })
}

pub fn save_secrets(
    path: &Path,
    record: &SecretsRecord,
    options: &SecretsOptions,
) -> SecretsSaveResult {
    if !is_valid_cipher_key(&record.cipher_key) {
        return Err(SecretsError::invalid());
    }
    let normalized = SecretsRecord {
        cipher_key: record.cipher_key.clone(),
        llm_key: normalize_optional(record.llm_key.as_deref()),
        admin_token: normalize_optional(record.admin_token.as_deref()),
    };
    let (envelope, backend, fallback_reason) = build_envelope(&normalized, options);
    let content = match serde_json::to_string_pretty(&envelope) {
        Ok(text) => format!("{text}\n"),
        Err(_) => return Err(SecretsError::write_failed()),
    };
    if !write_secrets_file(path, &content) {
        return Err(SecretsError::write_failed());
    }
    Ok(SecretsSave {
        backend,
        fallback_notice: backend == SecretsBackend::File0600,
        fallback_reason,
    })
}

pub fn ensure_secrets(
    path: &Path,
    options: &SecretsOptions,
    default_llm_key: Option<&str>,
) -> SecretsEnsureResult {
    ensure_secrets_with_random(path, options, default_llm_key, &mut random_bytes)
}

pub fn ensure_secrets_with_random(
    path: &Path,
    options: &SecretsOptions,
    default_llm_key: Option<&str>,
    random: &mut dyn FnMut(usize) -> Vec<u8>,
) -> SecretsEnsureResult {
    if path.exists() {
        let loaded = load_secrets(path, options)?;
        return Ok(SecretsEnsure {
            created: false,
            record: loaded.record,
            backend: loaded.backend,
            fallback_notice: loaded.fallback_notice,
            fallback_reason: loaded.fallback_reason,
        });
    }
    let record = SecretsRecord {
        cipher_key: generate_cipher_key_with(random),
        llm_key: normalize_optional(default_llm_key),
        admin_token: None,
    };
    let saved = save_secrets(path, &record, options)?;
    Ok(SecretsEnsure {
        created: true,
        record,
        backend: saved.backend,
        fallback_notice: saved.fallback_notice,
        fallback_reason: saved.fallback_reason,
    })
}

pub fn update_secrets(
    path: &Path,
    patch: &SecretsPatch,
    options: &SecretsOptions,
) -> SecretsUpdateResult {
    let loaded = load_secrets(path, options)?;
    let next = SecretsRecord {
        cipher_key: loaded.record.cipher_key,
        llm_key: match &patch.llm_key {
            Some(value) => normalize_optional(value.as_deref()),
            None => loaded.record.llm_key,
        },
        admin_token: match &patch.admin_token {
            Some(value) => normalize_optional(value.as_deref()),
            None => loaded.record.admin_token,
        },
    };
    let saved = save_secrets(path, &next, options)?;
    Ok(SecretsLoaded {
        record: next,
        backend: saved.backend,
        fallback_notice: saved.fallback_notice,
        fallback_reason: saved.fallback_reason,
    })
}

pub fn redact_secrets<T: AsRef<str>>(text: &str, values: &[T]) -> String {
    let mut unique: Vec<&str> = Vec::new();
    for value in values {
        let value = value.as_ref();
        if !value.is_empty() && !unique.contains(&value) {
            unique.push(value);
        }
    }
    unique.sort_by_key(|value| std::cmp::Reverse(value.len()));
    let mut output = text.to_string();
    for value in unique {
        if output.contains(value) {
            output = output.replace(value, SECRETS_REDACTED);
        }
    }
    output
}

fn normalize_optional(value: Option<&str>) -> Option<String> {
    match value {
        Some(text) if !text.is_empty() => Some(text.to_string()),
        _ => None,
    }
}

fn parse_optional_string(value: Option<&Value>) -> Option<Option<String>> {
    match value {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(text)) => Some(normalize_optional(Some(text.as_str()))),
        Some(_) => None,
    }
}

fn parse_record(text: &str) -> Option<SecretsRecord> {
    let parsed: Value = serde_json::from_str(text).ok()?;
    let object = parsed.as_object()?;
    let cipher_key = object.get("cipherKey")?.as_str()?;
    if !is_valid_cipher_key(cipher_key) {
        return None;
    }
    let llm_key = parse_optional_string(object.get("llmKey"))?;
    let admin_token = parse_optional_string(object.get("adminToken"))?;
    Some(SecretsRecord {
        cipher_key: cipher_key.to_string(),
        llm_key,
        admin_token,
    })
}

fn parse_envelope(text: &str) -> Result<ParsedEnvelope, SecretsError> {
    let parsed: Value = serde_json::from_str(text).map_err(|_| SecretsError::unreadable())?;
    let object = parsed.as_object().ok_or_else(SecretsError::unreadable)?;
    let schema = object
        .get("schema")
        .and_then(Value::as_u64)
        .ok_or_else(SecretsError::unreadable)?;
    if schema != u64::from(SECRETS_SCHEMA) {
        return Err(SecretsError::unreadable());
    }
    let backend_name = object
        .get("backend")
        .and_then(Value::as_str)
        .ok_or_else(SecretsError::unreadable)?;
    if backend_name == SECRETS_BACKEND_SAFE_STORAGE {
        return Err(SecretsError::legacy_safe_storage());
    }
    let backend = match backend_name {
        SECRETS_BACKEND_SECRET_SERVICE => SecretsBackend::SecretService,
        SECRETS_BACKEND_FILE => SecretsBackend::File0600,
        _ => return Err(SecretsError::unreadable()),
    };
    let payload = object
        .get("payload")
        .and_then(Value::as_str)
        .ok_or_else(SecretsError::unreadable)?;
    if payload.is_empty() {
        return Err(SecretsError::unreadable());
    }
    Ok(ParsedEnvelope {
        backend,
        payload: payload.to_string(),
    })
}

fn build_envelope(
    record: &SecretsRecord,
    options: &SecretsOptions,
) -> (SecretsEnvelope, SecretsBackend, Option<String>) {
    let plaintext = serde_json::to_string(record).unwrap_or_default();
    let (resolved, probe_notice) = resolve_backend_with_notice(options);
    if resolved == SecretsBackend::SecretService
        && let Some(keyring) = options.keyring.as_ref()
    {
        match encrypt_with_keyring(
            keyring.as_ref(),
            &options.service,
            &options.account,
            &plaintext,
        ) {
            Ok(payload) => {
                return (
                    SecretsEnvelope {
                        schema: SECRETS_SCHEMA,
                        backend: SecretsBackend::SecretService,
                        payload,
                    },
                    SecretsBackend::SecretService,
                    None,
                );
            }
            Err(error) => {
                let reason = format!(
                    "the system keyring could not store the encryption key ({error}); secrets are stored in a private file instead"
                );
                return (
                    SecretsEnvelope {
                        schema: SECRETS_SCHEMA,
                        backend: SecretsBackend::File0600,
                        payload: STANDARD.encode(plaintext.as_bytes()),
                    },
                    SecretsBackend::File0600,
                    Some(reason),
                );
            }
        }
    }
    (
        SecretsEnvelope {
            schema: SECRETS_SCHEMA,
            backend: SecretsBackend::File0600,
            payload: STANDARD.encode(plaintext.as_bytes()),
        },
        SecretsBackend::File0600,
        probe_notice,
    )
}

fn encrypt_with_keyring(
    keyring: &dyn KeyringBackend,
    service: &str,
    account: &str,
    plaintext: &str,
) -> Result<String, KeyringError> {
    let key_material = match keyring.get(service, account)? {
        Some(value) => {
            decode_key_material(&value).ok_or_else(|| KeyringError::new("invalid key material"))?
        }
        None => {
            let generated = generate_key_material();
            let encoded = STANDARD.encode(generated);
            keyring.set(service, account, &encoded)?;
            generated
        }
    };
    encrypt_payload(&key_material, plaintext)
        .ok_or_else(|| KeyringError::new("payload encryption failed"))
}

fn generate_key_material() -> [u8; KEY_MATERIAL_BYTES] {
    let bytes = random_bytes(KEY_MATERIAL_BYTES);
    let mut material = [0u8; KEY_MATERIAL_BYTES];
    material.copy_from_slice(&bytes[..KEY_MATERIAL_BYTES]);
    material
}

fn decode_key_material(value: &str) -> Option<[u8; KEY_MATERIAL_BYTES]> {
    let decoded = STANDARD.decode(value).ok()?;
    if decoded.len() != KEY_MATERIAL_BYTES {
        return None;
    }
    let mut material = [0u8; KEY_MATERIAL_BYTES];
    material.copy_from_slice(&decoded);
    Some(material)
}

fn encrypt_payload(key_material: &[u8; KEY_MATERIAL_BYTES], plaintext: &str) -> Option<String> {
    let nonce_bytes = random_bytes(NONCE_BYTES);
    let nonce_array: [u8; NONCE_BYTES] = nonce_bytes[..NONCE_BYTES].try_into().ok()?;
    let key: Key<Aes256Gcm> = Array::from(*key_material);
    let cipher = Aes256Gcm::new(&key);
    let nonce: Nonce<U12> = Array::from(nonce_array);
    let ciphertext = cipher.encrypt(&nonce, plaintext.as_bytes()).ok()?;
    let mut payload = Vec::with_capacity(NONCE_BYTES + ciphertext.len());
    payload.extend_from_slice(&nonce_array);
    payload.extend_from_slice(&ciphertext);
    Some(STANDARD.encode(payload))
}

fn decrypt_payload(key_material: &[u8; KEY_MATERIAL_BYTES], payload: &str) -> Option<String> {
    let raw = STANDARD.decode(payload).ok()?;
    if raw.len() <= NONCE_BYTES {
        return None;
    }
    let nonce_array: [u8; NONCE_BYTES] = raw[..NONCE_BYTES].try_into().ok()?;
    let key: Key<Aes256Gcm> = Array::from(*key_material);
    let cipher = Aes256Gcm::new(&key);
    let nonce: Nonce<U12> = Array::from(nonce_array);
    let plaintext = cipher.decrypt(&nonce, &raw[NONCE_BYTES..]).ok()?;
    String::from_utf8(plaintext).ok()
}

fn random_bytes(size: usize) -> Vec<u8> {
    let mut buffer = vec![0u8; size];
    getrandom::fill(&mut buffer).expect("os random source");
    buffer
}

fn write_secrets_file(path: &Path, content: &str) -> bool {
    private_fs::write_file_atomic(
        path,
        content.as_bytes(),
        SECRETS_DIR_MODE,
        SECRETS_FILE_MODE,
    )
    .is_ok()
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::SECRETS_FILE_MODE;
    use super::{
        CIPHER_KEY_BYTES, DEFAULT_KEYRING_ACCOUNT, DEFAULT_KEYRING_SERVICE, KeyringBackend,
        MemoryKeyring, SECRETS_REDACTED, SecretServiceKeyring, SecretsBackend, SecretsErrorCode,
        SecretsOptions, SecretsPatch, SecretsRecord, decode_key_material, ensure_secrets,
        ensure_secrets_with_random, generate_cipher_key, is_valid_cipher_key, load_secrets,
        redact_secrets, resolve_secrets_backend, save_secrets, update_secrets,
    };
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use serde_json::{Value, json};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "poph-secrets-{}-{}-{}",
                std::process::id(),
                label,
                id
            ));
            fs::create_dir_all(&path).expect("temp dir");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[cfg(unix)]
    fn mode_of(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).expect("metadata").permissions().mode() & 0o777
    }

    fn keyring_options(keyring: &Arc<MemoryKeyring>) -> SecretsOptions {
        SecretsOptions::with_keyring(keyring.clone())
    }

    #[test]
    fn cipher_key_is_32_random_bytes_as_base64() {
        let key = generate_cipher_key();
        assert!(is_valid_cipher_key(&key));
        assert_eq!(
            STANDARD.decode(&key).expect("base64").len(),
            CIPHER_KEY_BYTES
        );
        assert_ne!(generate_cipher_key(), key);
    }

    #[test]
    fn rejects_malformed_cipher_keys() {
        assert!(!is_valid_cipher_key(""));
        assert!(!is_valid_cipher_key("short"));
        assert!(!is_valid_cipher_key(&"x".repeat(44)));
    }

    #[test]
    fn uses_secret_service_when_keyring_is_available() {
        let keyring = Arc::new(MemoryKeyring::new());
        assert_eq!(
            resolve_secrets_backend(&keyring_options(&keyring)),
            SecretsBackend::SecretService
        );
    }

    #[test]
    fn falls_back_to_file_when_keyring_is_unavailable_or_probe_fails() {
        assert_eq!(
            resolve_secrets_backend(&SecretsOptions::file_only()),
            SecretsBackend::File0600
        );
        let unavailable = Arc::new(MemoryKeyring::unavailable());
        assert_eq!(
            resolve_secrets_backend(&keyring_options(&unavailable)),
            SecretsBackend::File0600
        );
        let failing = Arc::new(MemoryKeyring::new());
        failing.set_probe_error(Some("probe failed"));
        assert_eq!(
            resolve_secrets_backend(&keyring_options(&failing)),
            SecretsBackend::File0600
        );
    }

    #[test]
    fn creates_encrypted_secrets_bin_with_0600_permissions() {
        let dir = TempDir::new("encrypted");
        let path = dir.path().join("secrets.bin");
        let keyring = Arc::new(MemoryKeyring::new());
        let options = keyring_options(&keyring);
        let ensured = ensure_secrets(&path, &options, Some("sk-default")).expect("ensure");
        assert!(ensured.created);
        assert_eq!(ensured.backend, SecretsBackend::SecretService);
        assert!(!ensured.fallback_notice);
        assert!(is_valid_cipher_key(&ensured.record.cipher_key));
        assert_eq!(ensured.record.llm_key.as_deref(), Some("sk-default"));
        assert_eq!(ensured.record.admin_token, None);
        #[cfg(unix)]
        assert_eq!(mode_of(&path), SECRETS_FILE_MODE);
        let contents = fs::read_to_string(&path).expect("secrets content");
        assert!(!contents.contains(&ensured.record.cipher_key));
        assert!(!contents.contains("sk-default"));
        let envelope: Value = serde_json::from_str(&contents).expect("envelope");
        assert_eq!(envelope["schema"], json!(1));
        assert_eq!(envelope["backend"], json!("secret_service"));
        let stored = keyring
            .get_stored(DEFAULT_KEYRING_SERVICE, DEFAULT_KEYRING_ACCOUNT)
            .expect("key material stored");
        let material = decode_key_material(&stored).expect("valid key material");
        assert_ne!(STANDARD.encode(material), ensured.record.cipher_key);
        let loaded = load_secrets(&path, &options).expect("load");
        assert_eq!(
            loaded,
            super::SecretsLoaded {
                record: ensured.record.clone(),
                backend: SecretsBackend::SecretService,
                fallback_notice: false,
                fallback_reason: None,
            }
        );
        let entries: Vec<String> = fs::read_dir(dir.path())
            .expect("dir")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(entries, vec!["secrets.bin"]);
    }

    #[test]
    fn creates_0600_fallback_file_when_keyring_is_unavailable() {
        let dir = TempDir::new("fallback");
        let path = dir.path().join("secrets.bin");
        let options = SecretsOptions::file_only();
        let ensured = ensure_secrets(&path, &options, None).expect("ensure");
        assert!(ensured.created);
        assert_eq!(ensured.backend, SecretsBackend::File0600);
        assert!(ensured.fallback_notice);
        assert!(ensured.fallback_reason.is_some());
        #[cfg(unix)]
        assert_eq!(mode_of(&path), SECRETS_FILE_MODE);
        let envelope: Value =
            serde_json::from_str(&fs::read_to_string(&path).expect("content")).expect("json");
        assert_eq!(envelope["backend"], json!("file_0600"));
        let loaded = load_secrets(&path, &options).expect("load");
        assert_eq!(loaded.record, ensured.record);
        assert_eq!(loaded.backend, SecretsBackend::File0600);
        assert!(loaded.fallback_notice);
        assert!(loaded.fallback_reason.is_some());
    }

    #[test]
    fn falls_back_when_keyring_cannot_store_key_material() {
        let dir = TempDir::new("encrypt-failure");
        let path = dir.path().join("secrets.bin");
        let keyring = Arc::new(MemoryKeyring::new());
        keyring.set_set_error(Some("encryption failed"));
        let ensured =
            ensure_secrets(&path, &keyring_options(&keyring), None).expect("ensure fallback");
        assert_eq!(ensured.backend, SecretsBackend::File0600);
        assert!(ensured.fallback_notice);
        assert!(
            ensured
                .fallback_reason
                .as_deref()
                .is_some_and(|reason| reason.contains("keyring"))
        );
    }

    #[test]
    fn creates_private_parent_directory_for_nested_secrets_file() {
        let dir = TempDir::new("nested");
        let parent = dir.path().join("profile").join("local");
        let path = parent.join("secrets.bin");
        ensure_secrets(&path, &SecretsOptions::file_only(), None).expect("ensure");
        #[cfg(unix)]
        assert_eq!(mode_of(&parent), 0o700);
        #[cfg(unix)]
        assert_eq!(mode_of(&path), SECRETS_FILE_MODE);
    }

    #[test]
    fn generates_the_cipher_key_once_and_never_rotates_it() {
        let dir = TempDir::new("once");
        let path = dir.path().join("secrets.bin");
        let keyring = Arc::new(MemoryKeyring::new());
        let options = keyring_options(&keyring);
        let first = ensure_secrets_with_random(&path, &options, None, &mut |size| vec![7; size])
            .expect("first");
        assert!(first.created);
        let before = fs::read_to_string(&path).expect("content");
        let material_before = keyring.get_stored(DEFAULT_KEYRING_SERVICE, DEFAULT_KEYRING_ACCOUNT);
        let second = ensure_secrets_with_random(&path, &options, None, &mut |size| vec![9; size])
            .expect("second");
        assert!(!second.created);
        assert_eq!(second.record.cipher_key, first.record.cipher_key);
        assert_eq!(fs::read_to_string(&path).expect("content"), before);
        assert_eq!(
            keyring.get_stored(DEFAULT_KEYRING_SERVICE, DEFAULT_KEYRING_ACCOUNT),
            material_before
        );
    }

    #[test]
    fn refuses_to_regenerate_when_encrypted_file_cannot_be_decrypted() {
        let dir = TempDir::new("no-regen");
        let path = dir.path().join("secrets.bin");
        let keyring = Arc::new(MemoryKeyring::new());
        let first = ensure_secrets(&path, &keyring_options(&keyring), None).expect("first");
        assert!(first.created);
        let before = fs::read_to_string(&path).expect("content");
        let second =
            ensure_secrets(&path, &SecretsOptions::file_only(), None).expect_err("must refuse");
        assert_eq!(second.code, SecretsErrorCode::SecretsUnreadable);
        assert_eq!(second.message, "secrets.bin could not be decrypted");
        assert_eq!(fs::read_to_string(&path).expect("content"), before);
    }

    #[test]
    fn refuses_encrypted_file_when_decryption_fails() {
        let dir = TempDir::new("decrypt-fail");
        let path = dir.path().join("secrets.bin");
        let keyring = Arc::new(MemoryKeyring::new());
        ensure_secrets(&path, &keyring_options(&keyring), None).expect("ensure");
        let other = Arc::new(MemoryKeyring::new());
        let error = load_secrets(&path, &keyring_options(&other)).expect_err("must fail");
        assert_eq!(error.code, SecretsErrorCode::SecretsUnreadable);
        assert_eq!(error.message, "secrets.bin could not be decrypted");
        let contents = fs::read_to_string(&path).expect("content");
        let mut envelope: Value = serde_json::from_str(&contents).expect("envelope");
        let payload = STANDARD
            .decode(envelope["payload"].as_str().expect("payload"))
            .expect("base64");
        let mut tampered = payload.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0xff;
        envelope["payload"] = json!(STANDARD.encode(tampered));
        fs::write(&path, serde_json::to_string(&envelope).expect("json")).expect("write");
        let error = load_secrets(&path, &keyring_options(&keyring)).expect_err("must fail");
        assert_eq!(error.code, SecretsErrorCode::SecretsUnreadable);
        assert_eq!(error.message, "secrets.bin could not be decrypted");
    }

    #[test]
    fn reports_unreadable_when_keyring_read_fails() {
        let dir = TempDir::new("keyring-get-fail");
        let path = dir.path().join("secrets.bin");
        let keyring = Arc::new(MemoryKeyring::new());
        ensure_secrets(&path, &keyring_options(&keyring), None).expect("ensure");
        keyring.set_get_error(Some("keyring locked"));
        let error = load_secrets(&path, &keyring_options(&keyring)).expect_err("must fail");
        assert_eq!(error.code, SecretsErrorCode::SecretsUnreadable);
        assert_eq!(error.message, "secrets.bin could not be decrypted");
    }

    #[test]
    fn corrupt_envelope_returns_secrets_unreadable() {
        let dir = TempDir::new("corrupt");
        let path = dir.path().join("secrets.bin");
        let options = SecretsOptions::file_only();
        let cases = [
            "not json".to_string(),
            "[]".to_string(),
            json!({"schema": 2, "backend": "file_0600", "payload": "e30="}).to_string(),
            json!({"schema": 1, "backend": "unknown", "payload": "e30="}).to_string(),
            json!({"schema": 1, "backend": "file_0600", "payload": ""}).to_string(),
            json!({"schema": 1, "backend": "file_0600", "payload": "***"}).to_string(),
        ];
        for case in cases {
            fs::write(&path, &case).expect("write");
            let error = load_secrets(&path, &options).expect_err("corrupt envelope");
            assert_eq!(error.code, SecretsErrorCode::SecretsUnreadable);
            assert_eq!(error.message, "secrets.bin could not be decrypted");
        }
        fs::write(
            &path,
            json!({"schema": 1, "backend": "file_0600", "payload": "e30="}).to_string(),
        )
        .expect("write");
        let error = load_secrets(&path, &options).expect_err("invalid record");
        assert_eq!(error.code, SecretsErrorCode::InvalidSecrets);
        assert_eq!(error.message, "secrets.bin has an invalid format");
    }

    #[test]
    fn stores_llm_key_and_admin_token_while_preserving_cipher_key() {
        let dir = TempDir::new("updates");
        let path = dir.path().join("secrets.bin");
        let keyring = Arc::new(MemoryKeyring::new());
        let options = keyring_options(&keyring);
        let ensured = ensure_secrets(&path, &options, None).expect("ensure");
        let material_before = keyring.get_stored(DEFAULT_KEYRING_SERVICE, DEFAULT_KEYRING_ACCOUNT);
        let llm = update_secrets(
            &path,
            &SecretsPatch::new().with_llm_key(Some("sk-llm-secret")),
            &options,
        )
        .expect("update llm");
        assert_eq!(llm.record.cipher_key, ensured.record.cipher_key);
        assert_eq!(llm.record.llm_key.as_deref(), Some("sk-llm-secret"));
        assert_eq!(llm.record.admin_token, None);
        let token = update_secrets(
            &path,
            &SecretsPatch::new().with_admin_token(Some("poph_admin_secret")),
            &options,
        )
        .expect("update token");
        assert_eq!(token.record.cipher_key, ensured.record.cipher_key);
        assert_eq!(token.record.llm_key.as_deref(), Some("sk-llm-secret"));
        assert_eq!(
            token.record.admin_token.as_deref(),
            Some("poph_admin_secret")
        );
        assert_eq!(token.backend, SecretsBackend::SecretService);
        let contents = fs::read_to_string(&path).expect("content");
        assert!(!contents.contains("sk-llm-secret"));
        assert!(!contents.contains("poph_admin_secret"));
        assert!(!contents.contains(&ensured.record.cipher_key));
        assert_eq!(
            keyring.get_stored(DEFAULT_KEYRING_SERVICE, DEFAULT_KEYRING_ACCOUNT),
            material_before
        );
        let loaded = load_secrets(&path, &options).expect("load");
        assert_eq!(
            loaded.record,
            SecretsRecord {
                cipher_key: ensured.record.cipher_key,
                llm_key: Some("sk-llm-secret".to_string()),
                admin_token: Some("poph_admin_secret".to_string()),
            }
        );
    }

    #[test]
    fn clears_an_optional_secret_with_null() {
        let dir = TempDir::new("clear");
        let path = dir.path().join("secrets.bin");
        let options = SecretsOptions::file_only();
        ensure_secrets(&path, &options, Some("sk-old")).expect("ensure");
        let updated = update_secrets(&path, &SecretsPatch::new().with_llm_key(None), &options)
            .expect("update");
        assert_eq!(updated.record.llm_key, None);
        assert!(updated.fallback_notice);
    }

    #[test]
    fn reports_a_missing_file_on_update_and_load() {
        let dir = TempDir::new("missing");
        let path = dir.path().join("missing.bin");
        let options = SecretsOptions::file_only();
        let load_error = load_secrets(&path, &options).expect_err("load missing");
        assert_eq!(load_error.code, SecretsErrorCode::SecretsMissing);
        assert_eq!(load_error.message, "secrets.bin does not exist");
        let update_error = update_secrets(
            &path,
            &SecretsPatch::new().with_llm_key(Some("x")),
            &options,
        )
        .expect_err("update missing");
        assert_eq!(update_error.code, SecretsErrorCode::SecretsMissing);
        assert_eq!(update_error.message, "secrets.bin does not exist");
    }

    #[test]
    fn rejects_saving_an_invalid_cipher_key() {
        let dir = TempDir::new("invalid-key");
        let path = dir.path().join("secrets.bin");
        let record = SecretsRecord {
            cipher_key: "bad".to_string(),
            llm_key: None,
            admin_token: None,
        };
        let error =
            save_secrets(&path, &record, &SecretsOptions::file_only()).expect_err("invalid key");
        assert_eq!(error.code, SecretsErrorCode::InvalidSecrets);
        assert_eq!(error.message, "secrets.bin has an invalid format");
        assert!(!path.exists());
    }

    #[test]
    fn redacts_every_secret_value_longest_first() {
        let text = "cipher abcdef token abcdef-123 and key sk-key";
        assert_eq!(
            redact_secrets(text, &["abcdef", "abcdef-123", "sk-key", ""]),
            format!(
                "cipher {SECRETS_REDACTED} token {SECRETS_REDACTED} and key {SECRETS_REDACTED}"
            )
        );
    }

    #[test]
    fn redaction_leaves_text_without_secrets_unchanged() {
        assert_eq!(redact_secrets("plain output", &["sk-key"]), "plain output");
        let empty: [&str; 0] = [];
        assert_eq!(redact_secrets("plain output", &empty), "plain output");
    }

    struct KeyringCleanup {
        backend: SecretServiceKeyring,
        service: String,
        account: String,
    }

    impl Drop for KeyringCleanup {
        fn drop(&mut self) {
            let _ = self.backend.delete(&self.service, &self.account);
        }
    }

    #[test]
    #[ignore]
    fn secret_service_live() {
        let service = "pop-harness-test";
        let account = "secrets-live";
        let backend = SecretServiceKeyring;
        let available = backend
            .is_available(service, account)
            .expect("probe real secret service");
        assert!(available, "real secret service is not available");
        backend.delete(service, account).expect("clean entry");
        let _cleanup = KeyringCleanup {
            backend,
            service: service.to_string(),
            account: account.to_string(),
        };
        let dir = TempDir::new("live");
        let options = SecretsOptions::new()
            .with_service(service)
            .with_account(account);
        let path = dir.path().join("secrets.bin");
        let ensured =
            ensure_secrets(&path, &options, Some("sk-live-throwaway")).expect("ensure live");
        assert!(ensured.created);
        assert_eq!(ensured.backend, SecretsBackend::SecretService);
        assert!(!ensured.fallback_notice);
        let loaded = load_secrets(&path, &options).expect("load live");
        assert_eq!(loaded.record, ensured.record);
        assert_eq!(loaded.backend, SecretsBackend::SecretService);
        let updated = update_secrets(
            &path,
            &SecretsPatch::new().with_admin_token(Some("poph_admin_live_throwaway")),
            &options,
        )
        .expect("update live");
        assert_eq!(
            updated.record.admin_token.as_deref(),
            Some("poph_admin_live_throwaway")
        );
        assert_eq!(updated.record.cipher_key, ensured.record.cipher_key);
        let reloaded = load_secrets(&path, &options).expect("reload live");
        assert_eq!(reloaded.record, updated.record);
        let stored = backend
            .get(service, account)
            .expect("read live key material")
            .expect("key material present");
        assert!(decode_key_material(&stored).is_some());
        backend.delete(service, account).expect("delete live entry");
        assert!(
            backend
                .get(service, account)
                .expect("read after delete")
                .is_none()
        );
    }
}
