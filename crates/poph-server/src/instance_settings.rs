use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use poph_types::{HarnessConfig, Secret};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::cipher::CipherKey;

pub const MANAGED_FILE: &str = "managed.json";
pub const MANAGED_VERSION: u32 = 1;
pub const WRITE_LOCK_FILE: &str = "managed-write.lock";
const SAVED_KEY_FIELD: &str = "api_key";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagedToken {
    pub label: String,
    pub hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SavedModel {
    #[serde(default)]
    pub url_base: String,
    #[serde(default)]
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encrypted_key: Option<String>,
}

impl SavedModel {
    fn is_empty(&self) -> bool {
        self.url_base.trim().is_empty()
            && self.model.trim().is_empty()
            && self.encrypted_key.as_deref().is_none_or(str::is_empty)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagedFile {
    pub version: u32,
    #[serde(default)]
    pub tokens: Vec<ManagedToken>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<SavedModel>,
}

impl ManagedFile {
    pub fn empty() -> Self {
        Self {
            version: MANAGED_VERSION,
            tokens: Vec::new(),
            model: None,
        }
    }
}

pub fn managed_path(directory: &Path) -> PathBuf {
    directory.join(MANAGED_FILE)
}

pub fn read_managed(directory: &Path) -> Result<Option<ManagedFile>, String> {
    let path = managed_path(directory);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("could not read {}: {error}", path.display())),
    };
    let file: ManagedFile = serde_json::from_str(&text).map_err(|error| {
        format!(
            "{} is not a valid managed state file: {error}",
            path.display()
        )
    })?;
    if file.version != MANAGED_VERSION {
        return Err(format!(
            "{} is at version {}, and this program supports version {MANAGED_VERSION}",
            path.display(),
            file.version
        ));
    }
    if file
        .tokens
        .iter()
        .any(|managed| managed.label.trim().is_empty() || managed.hash.is_empty())
    {
        return Err(format!(
            "{} has a token entry without a label or hash",
            path.display()
        ));
    }
    if let Some(model) = &file.model
        && let Some(encrypted) = &model.encrypted_key
        && (encrypted.is_empty() || hex_decode(encrypted).is_err())
    {
        return Err(format!(
            "{} has a saved model key that is not valid ciphertext",
            path.display()
        ));
    }
    Ok(Some(file))
}

pub fn write_managed(directory: &Path, managed: &ManagedFile) -> Result<(), String> {
    let path = managed_path(directory);
    let mut text = serde_json::to_string_pretty(managed)
        .map_err(|error| format!("could not encode {}: {error}", path.display()))?;
    text.push('\n');
    write_private_atomic(&path, text.as_bytes())
}

pub fn lock_managed_write(directory: &Path) -> Result<File, String> {
    let path = directory.join(WRITE_LOCK_FILE);
    let lock = open_private_lock(&path)?;
    lock.lock()
        .map_err(|error| format!("could not lock {}: {error}", path.display()))?;
    Ok(lock)
}

pub fn open_private_lock(path: &Path) -> Result<File, String> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options
        .open(path)
        .map_err(|error| format!("could not open the lock {}: {error}", path.display()))?;
    set_private_file_permissions(path)?;
    Ok(file)
}

pub fn ensure_private_directory(path: &Path) -> Result<(), String> {
    match fs::metadata(path) {
        Ok(metadata) => {
            if !metadata.is_dir() {
                return Err(format!("{} exists and is not a folder", path.display()));
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir(path)
                .map_err(|error| format!("could not create {}: {error}", path.display()))?;
        }
        Err(error) => {
            return Err(format!("could not inspect {}: {error}", path.display()));
        }
    }
    set_private_directory_permissions(path)
}

#[cfg(unix)]
pub fn set_private_directory_permissions(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
        .map_err(|error| format!("could not protect {}: {error}", path.display()))
}

#[cfg(not(unix))]
pub fn set_private_directory_permissions(_path: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(unix)]
pub fn set_private_file_permissions(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|error| format!("could not protect {}: {error}", path.display()))
}

#[cfg(not(unix))]
pub fn set_private_file_permissions(_path: &Path) -> Result<(), String> {
    Ok(())
}

pub fn write_private_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("{} has no usable file name", path.display()))?;
    let temp = parent.join(format!(
        ".{name}.tmp-{}-{}",
        std::process::id(),
        now_millis()
    ));
    let result = (|| -> Result<(), String> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&temp)
            .map_err(|error| format!("could not create {}: {error}", temp.display()))?;
        file.write_all(bytes)
            .map_err(|error| format!("could not write {}: {error}", temp.display()))?;
        file.sync_all()
            .map_err(|error| format!("could not sync {}: {error}", temp.display()))?;
        set_private_file_permissions(&temp)?;
        fs::rename(&temp, path)
            .map_err(|error| format!("could not replace {}: {error}", path.display()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverrideSource {
    File,
    Environment,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LlmOverrides {
    pub url_base: Option<OverrideSource>,
    pub model: Option<OverrideSource>,
    pub key_env: Option<OverrideSource>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelSource {
    Default,
    Saved,
    File,
    Environment,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EffectiveModel {
    pub url_base: String,
    pub model: String,
    pub has_key: bool,
    pub url_base_source: ModelSource,
    pub model_source: ModelSource,
    pub key_source: ModelSource,
    pub url_base_read_only: bool,
    pub model_read_only: bool,
    pub key_read_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SavedModelView {
    pub url_base: String,
    pub model: String,
    pub has_key: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReloadOutcome {
    Applied,
    RolledBack { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReloadStatus {
    pub generation: u64,
    pub applied: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstanceModelView {
    pub effective: EffectiveModel,
    pub saved: SavedModelView,
    pub last_reload: Option<ReloadStatus>,
}

pub struct ModelSettingsInput {
    pub url_base: String,
    pub model: String,
    pub api_key: Option<Secret>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsError {
    ReloadInProgress,
    Storage(String),
}

impl std::fmt::Display for SettingsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ReloadInProgress => {
                write!(f, "another instance settings reload is still in progress")
            }
            Self::Storage(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for SettingsError {}

#[derive(Debug, Clone)]
pub struct PendingReload {
    pub generation: u64,
    pub candidate: SavedModel,
}

#[derive(Debug, Clone)]
pub struct ResolvedInstance {
    pub config: HarnessConfig,
    pub environment: BTreeMap<String, String>,
    pub effective: EffectiveModel,
}

struct State {
    applied: Option<SavedModel>,
    pending: Option<Pending>,
    last_reload: Option<ReloadStatus>,
    next_generation: u64,
}

struct Pending {
    generation: u64,
    previous: Option<SavedModel>,
    candidate: SavedModel,
}

struct Inner {
    directory: PathBuf,
    cipher_key: CipherKey,
    base_config: HarnessConfig,
    overrides: LlmOverrides,
    environment: BTreeMap<String, String>,
    state: Mutex<State>,
    generation: watch::Sender<u64>,
}

#[derive(Clone)]
pub struct InstanceSettings {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for InstanceSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InstanceSettings")
            .field("directory", &self.inner.directory)
            .finish_non_exhaustive()
    }
}

impl InstanceSettings {
    pub fn new(
        directory: PathBuf,
        cipher_key: CipherKey,
        base_config: HarnessConfig,
        overrides: LlmOverrides,
        environment: BTreeMap<String, String>,
    ) -> Result<Self, String> {
        let managed = read_managed(&directory)?;
        let applied = managed.and_then(|file| file.model);
        if let Some(model) = &applied {
            decrypt_saved_key(&cipher_key, model)?;
        }
        let (generation, _) = watch::channel(0u64);
        Ok(Self {
            inner: Arc::new(Inner {
                directory,
                cipher_key,
                base_config,
                overrides,
                environment,
                state: Mutex::new(State {
                    applied,
                    pending: None,
                    last_reload: None,
                    next_generation: 0,
                }),
                generation,
            }),
        })
    }

    pub fn saved_model(&self) -> Option<SavedModel> {
        self.lock().applied.clone()
    }

    pub fn pending_reload(&self) -> Option<PendingReload> {
        self.lock().pending.as_ref().map(|pending| PendingReload {
            generation: pending.generation,
            candidate: pending.candidate.clone(),
        })
    }

    pub fn confirm_reload(&self, generation: u64) {
        let mut state = self.lock();
        if state
            .pending
            .as_ref()
            .is_some_and(|pending| pending.generation == generation)
        {
            let pending = state.pending.take().expect("pending checked");
            state.applied = Some(pending.candidate);
            state.last_reload = Some(ReloadStatus {
                generation,
                applied: true,
                reason: None,
            });
        }
    }

    pub fn rollback_reload(&self, generation: u64, reason: &str) {
        let mut state = self.lock();
        let Some(pending) = state.pending.take() else {
            return;
        };
        if pending.generation != generation {
            state.pending = Some(pending);
            return;
        }
        let mut secrets = Vec::new();
        if let Ok(plain) = decrypt_saved_key(&self.inner.cipher_key, &pending.candidate)
            && let Some(key) = plain.api_key
        {
            secrets.push(key.expose().clone());
        }
        if let Some(previous) = &pending.previous
            && let Ok(plain) = decrypt_saved_key(&self.inner.cipher_key, previous)
            && let Some(key) = plain.api_key
        {
            secrets.push(key.expose().clone());
        }
        let reason = redact(reason, &secrets);
        if let Err(error) =
            self.restore_previous_model(&pending.candidate, pending.previous.as_ref())
        {
            tracing::warn!(
                target: "poph_server::instance_settings",
                reason = %redact(&error, &secrets),
                "could not restore the previous saved model settings on disk"
            );
        }
        state.last_reload = Some(ReloadStatus {
            generation,
            applied: false,
            reason: Some(reason),
        });
    }

    pub fn view(&self) -> InstanceModelView {
        let state = self.lock();
        let saved = state
            .pending
            .as_ref()
            .map(|pending| pending.candidate.clone())
            .or_else(|| state.applied.clone());
        let effective = match self.effective_model(saved.as_ref()) {
            Ok(effective) => effective,
            Err(_) => self.fallback_effective(saved.as_ref()),
        };
        let saved_view = match saved.as_ref() {
            Some(model) => SavedModelView {
                url_base: model.url_base.clone(),
                model: model.model.clone(),
                has_key: model
                    .encrypted_key
                    .as_deref()
                    .is_some_and(|value| !value.is_empty()),
            },
            None => SavedModelView {
                url_base: String::new(),
                model: String::new(),
                has_key: false,
            },
        };
        InstanceModelView {
            effective,
            saved: saved_view,
            last_reload: state.last_reload.clone(),
        }
    }

    pub fn resolve(&self, saved: Option<&SavedModel>) -> Result<ResolvedInstance, String> {
        let mut config = self.inner.base_config.clone();
        let plain = decrypt_saved_key(
            &self.inner.cipher_key,
            saved.unwrap_or(&SavedModel::default()),
        )?;
        if self.inner.overrides.url_base.is_none() && !plain.url_base.trim().is_empty() {
            config.llm.url_base = plain.url_base.clone();
        }
        if self.inner.overrides.model.is_none() && !plain.model.trim().is_empty() {
            config.llm.model = plain.model.clone();
        }
        config.validate().map_err(|error| error.to_string())?;
        let mut environment = self.inner.environment.clone();
        let environment_key = environment
            .get(&config.llm.api_key_env)
            .map(|value| !value.trim().is_empty())
            .unwrap_or(false);
        if !environment_key && let Some(key) = &plain.api_key {
            environment.insert(config.llm.api_key_env.clone(), key.expose().clone());
        }
        let effective = self.effective_model(saved)?;
        Ok(ResolvedInstance {
            config,
            environment,
            effective,
        })
    }

    pub fn save_model(&self, input: ModelSettingsInput) -> Result<u64, SettingsError> {
        let mut state = self.lock();
        if state.pending.is_some() {
            return Err(SettingsError::ReloadInProgress);
        }
        let _file_lock =
            lock_managed_write(&self.inner.directory).map_err(SettingsError::Storage)?;
        let mut managed = read_managed(&self.inner.directory)
            .map_err(SettingsError::Storage)?
            .unwrap_or_else(ManagedFile::empty);
        let previous = state.applied.clone();
        let encrypted_key = match input.api_key {
            Some(key) if key.expose().trim().is_empty() => None,
            Some(key) => Some(
                encrypt_saved_key(&self.inner.cipher_key, &key).map_err(SettingsError::Storage)?,
            ),
            None => managed
                .model
                .as_ref()
                .and_then(|model| model.encrypted_key.clone())
                .or_else(|| {
                    previous
                        .as_ref()
                        .and_then(|model| model.encrypted_key.clone())
                }),
        };
        let candidate = SavedModel {
            url_base: input.url_base.trim().to_owned(),
            model: input.model.trim().to_owned(),
            encrypted_key,
        };
        managed.model = if candidate.is_empty() {
            None
        } else {
            Some(candidate.clone())
        };
        write_managed(&self.inner.directory, &managed).map_err(SettingsError::Storage)?;
        state.next_generation += 1;
        let generation = state.next_generation;
        state.pending = Some(Pending {
            generation,
            previous,
            candidate,
        });
        self.inner.generation.send_replace(generation);
        Ok(generation)
    }

    pub fn wait_for_reload(
        &self,
        served_generation: u64,
    ) -> impl std::future::Future<Output = u64> + Send + 'static {
        let inner = Arc::clone(&self.inner);
        async move {
            let mut receiver = inner.generation.subscribe();
            loop {
                let current = *receiver.borrow_and_update();
                if current > served_generation {
                    return current;
                }
                if receiver.changed().await.is_err() {
                    return served_generation;
                }
            }
        }
    }

    pub fn generation(&self) -> u64 {
        *self.inner.generation.borrow()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.inner
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn effective_model(&self, saved: Option<&SavedModel>) -> Result<EffectiveModel, String> {
        let plain = decrypt_saved_key(
            &self.inner.cipher_key,
            saved.unwrap_or(&SavedModel::default()),
        )?;
        Ok(self.effective_from_plain(&plain))
    }

    fn fallback_effective(&self, saved: Option<&SavedModel>) -> EffectiveModel {
        let saved_has_key = saved
            .and_then(|model| model.encrypted_key.as_deref())
            .is_some_and(|value| !value.is_empty());
        self.effective_from_plain(&SavedPlain {
            url_base: saved
                .map(|model| model.url_base.clone())
                .unwrap_or_default(),
            model: saved.map(|model| model.model.clone()).unwrap_or_default(),
            api_key: saved_has_key.then(|| Secret::new(String::new())),
        })
    }

    fn effective_from_plain(&self, plain: &SavedPlain) -> EffectiveModel {
        let base = &self.inner.base_config;
        let environment_key = self
            .inner
            .environment
            .get(&base.llm.api_key_env)
            .map(|value| !value.trim().is_empty())
            .unwrap_or(false);
        let url_base_from_saved = !plain.url_base.trim().is_empty();
        let model_from_saved = !plain.model.trim().is_empty();
        let saved_key = plain.api_key.is_some();
        let url_base_source = match self.inner.overrides.url_base {
            Some(OverrideSource::File) => ModelSource::File,
            Some(OverrideSource::Environment) => ModelSource::Environment,
            None if url_base_from_saved => ModelSource::Saved,
            None => ModelSource::Default,
        };
        let model_source = match self.inner.overrides.model {
            Some(OverrideSource::File) => ModelSource::File,
            Some(OverrideSource::Environment) => ModelSource::Environment,
            None if model_from_saved => ModelSource::Saved,
            None => ModelSource::Default,
        };
        let key_source = if environment_key {
            ModelSource::Environment
        } else if saved_key {
            ModelSource::Saved
        } else {
            ModelSource::Default
        };
        EffectiveModel {
            url_base: if self.inner.overrides.url_base.is_none() && url_base_from_saved {
                plain.url_base.clone()
            } else {
                base.llm.url_base.clone()
            },
            model: if self.inner.overrides.model.is_none() && model_from_saved {
                plain.model.clone()
            } else {
                base.llm.model.clone()
            },
            has_key: environment_key || saved_key,
            url_base_source,
            model_source,
            key_source,
            url_base_read_only: self.inner.overrides.url_base.is_some(),
            model_read_only: self.inner.overrides.model.is_some(),
            key_read_only: environment_key,
        }
    }

    fn restore_previous_model(
        &self,
        candidate: &SavedModel,
        previous: Option<&SavedModel>,
    ) -> Result<(), String> {
        let _file_lock = lock_managed_write(&self.inner.directory)?;
        let mut managed = read_managed(&self.inner.directory)?.unwrap_or_else(ManagedFile::empty);
        if managed.model.as_ref() != Some(candidate)
            && !(managed.model.is_none() && candidate.is_empty())
        {
            return Ok(());
        }
        managed.model = previous.filter(|model| !model.is_empty()).cloned();
        write_managed(&self.inner.directory, &managed)
    }
}

struct SavedPlain {
    url_base: String,
    model: String,
    api_key: Option<Secret>,
}

fn encrypt_saved_key(cipher_key: &CipherKey, key: &Secret) -> Result<String, String> {
    let mut values = BTreeMap::new();
    values.insert(SAVED_KEY_FIELD.to_owned(), key.expose().clone());
    let blob = cipher_key
        .cifrar(&values)
        .map_err(|error| format!("could not encrypt the model key: {error}"))?;
    Ok(hex_encode(&blob))
}

fn decrypt_saved_key(cipher_key: &CipherKey, saved: &SavedModel) -> Result<SavedPlain, String> {
    let api_key = match saved.encrypted_key.as_deref() {
        Some(encrypted) if !encrypted.is_empty() => {
            let blob = hex_decode(encrypted)
                .map_err(|_| "the saved model key does not have the expected format".to_owned())?;
            let values = cipher_key.decifrar(&blob).map_err(|error| {
                format!("could not open the saved model key with the current cipher key: {error}")
            })?;
            values
                .get(SAVED_KEY_FIELD)
                .filter(|value| !value.trim().is_empty())
                .map(|value| Secret::new(value.clone()))
        }
        _ => None,
    };
    Ok(SavedPlain {
        url_base: saved.url_base.clone(),
        model: saved.model.clone(),
        api_key,
    })
}

fn redact(text: &str, secrets: &[String]) -> String {
    let mut sanitized = text.to_owned();
    for secret in secrets {
        if !secret.is_empty() {
            sanitized = sanitized.replace(secret, "[hidden]");
        }
    }
    sanitized
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

fn hex_decode(text: &str) -> Result<Vec<u8>, ()> {
    if !text.len().is_multiple_of(2) {
        return Err(());
    }
    let bytes = text.as_bytes();
    let mut output = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks(2) {
        let high = (pair[0] as char).to_digit(16).ok_or(())?;
        let low = (pair[1] as char).to_digit(16).ok_or(())?;
        output.push(((high << 4) | low) as u8);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let index = COUNTER.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!(
            "poph-instance-settings-{label}-{}-{index}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("creates the test folder");
        directory
    }

    fn base_config(directory: &Path) -> HarnessConfig {
        let mut config = HarnessConfig::default();
        config.data.directory = directory.join("data");
        config.validate().expect("valid base configuration");
        config
    }

    fn environment(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    fn cipher(value: &str) -> CipherKey {
        CipherKey::derive(value).expect("cipher key")
    }

    fn settings_with(
        directory: &Path,
        config: HarnessConfig,
        overrides: LlmOverrides,
        cached: BTreeMap<String, String>,
    ) -> InstanceSettings {
        InstanceSettings::new(
            directory.to_path_buf(),
            cipher("test-cipher-key"),
            config,
            overrides,
            cached,
        )
        .expect("settings")
    }

    fn input(url_base: &str, model: &str, api_key: Option<&str>) -> ModelSettingsInput {
        ModelSettingsInput {
            url_base: url_base.to_owned(),
            model: model.to_owned(),
            api_key: api_key.map(|value| Secret::new(value.to_owned())),
        }
    }

    #[test]
    fn managed_file_round_trip_encrypts_key_and_preserves_tokens() {
        let directory = temp_dir("round-trip");
        let managed = ManagedFile {
            version: MANAGED_VERSION,
            tokens: vec![ManagedToken {
                label: "first-admin".to_owned(),
                hash: "argon2-hash-placeholder".to_owned(),
            }],
            model: None,
        };
        write_managed(&directory, &managed).expect("writes managed file");
        let settings = settings_with(
            &directory,
            base_config(&directory),
            LlmOverrides::default(),
            environment(&[]),
        );
        let secret = "sk-secret-sentinel-91ac";
        let generation = settings
            .save_model(input("http://127.0.0.1:9000/v1", "model-a", Some(secret)))
            .expect("saves model");
        assert_eq!(generation, 1);
        assert_eq!(
            settings.pending_reload().map(|pending| pending.generation),
            Some(1)
        );
        let raw = fs::read_to_string(managed_path(&directory)).expect("reads managed.json");
        assert!(
            !raw.contains(secret),
            "plaintext key in managed.json: {raw}"
        );
        let stored: ManagedFile = serde_json::from_str(&raw).expect("valid managed.json");
        assert_eq!(stored.tokens, managed.tokens);
        let saved = stored.model.clone().expect("saved model");
        assert_eq!(saved.url_base, "http://127.0.0.1:9000/v1");
        assert_eq!(saved.model, "model-a");
        let blob = hex_decode(saved.encrypted_key.as_deref().expect("ciphertext"))
            .expect("hex ciphertext");
        let opened = cipher("test-cipher-key")
            .decifrar(&blob)
            .expect("opens with the cipher key");
        assert_eq!(
            opened.get(SAVED_KEY_FIELD).map(String::as_str),
            Some(secret)
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(managed_path(&directory))
                .expect("stat")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        let view = settings.view();
        assert_eq!(view.effective.url_base, "http://127.0.0.1:9000/v1");
        assert_eq!(view.effective.model, "model-a");
        assert!(view.effective.has_key);
        assert_eq!(view.effective.url_base_source, ModelSource::Saved);
        assert_eq!(view.effective.key_source, ModelSource::Saved);
        assert!(!view.effective.url_base_read_only);
        assert_eq!(view.saved.url_base, "http://127.0.0.1:9000/v1");
        assert!(view.saved.has_key);
        assert!(view.last_reload.is_none());

        settings.confirm_reload(1);
        assert!(settings.pending_reload().is_none());
        let view = settings.view();
        assert_eq!(
            view.last_reload,
            Some(ReloadStatus {
                generation: 1,
                applied: true,
                reason: None,
            })
        );
        settings
            .save_model(input("http://127.0.0.1:9000/v1", "model-b", None))
            .expect("keeps the previous key");
        let stored: ManagedFile =
            serde_json::from_str(&fs::read_to_string(managed_path(&directory)).expect("reads"))
                .expect("valid managed.json");
        assert_eq!(
            stored
                .model
                .as_ref()
                .and_then(|model| model.encrypted_key.clone()),
            saved.encrypted_key,
            "saving without a key keeps the stored ciphertext"
        );
        settings.confirm_reload(2);
        settings
            .save_model(input("http://127.0.0.1:9000/v1", "model-b", Some("   ")))
            .expect("clears the key");
        let view = settings.view();
        assert!(!view.saved.has_key);
        assert!(!view.effective.has_key);
        let raw = fs::read_to_string(managed_path(&directory)).expect("reads managed.json");
        assert!(!raw.contains("encrypted_key"));
    }

    #[test]
    fn precedence_resolves_default_then_saved_then_file_then_environment() {
        let directory = temp_dir("precedence");
        let settings = settings_with(
            &directory,
            base_config(&directory),
            LlmOverrides::default(),
            environment(&[]),
        );
        let saved = SavedModel {
            url_base: "http://saved.example/v1".to_owned(),
            model: "saved-model".to_owned(),
            encrypted_key: Some(
                encrypt_saved_key(
                    &cipher("test-cipher-key"),
                    &Secret::new("saved-key".to_owned()),
                )
                .expect("encrypts"),
            ),
        };
        let resolved = settings.resolve(Some(&saved)).expect("resolves saved");
        assert_eq!(resolved.config.llm.url_base, "http://saved.example/v1");
        assert_eq!(resolved.config.llm.model, "saved-model");
        assert_eq!(
            resolved.environment.get("LLM_API_KEY").map(String::as_str),
            Some("saved-key")
        );
        assert_eq!(resolved.effective.url_base_source, ModelSource::Saved);
        assert_eq!(resolved.effective.model_source, ModelSource::Saved);
        assert_eq!(resolved.effective.key_source, ModelSource::Saved);
        assert!(resolved.effective.has_key);
        assert!(!resolved.effective.key_read_only);

        let mut file_config = base_config(&directory);
        file_config.llm.url_base = "http://file.example/v1".to_owned();
        file_config.llm.model = "file-model".to_owned();
        file_config.llm.api_key_env = "CUSTOM_LLM_KEY".to_owned();
        let file_settings = settings_with(
            &directory,
            file_config,
            LlmOverrides {
                url_base: Some(OverrideSource::File),
                model: Some(OverrideSource::File),
                key_env: Some(OverrideSource::File),
            },
            environment(&[]),
        );
        let resolved = file_settings
            .resolve(Some(&saved))
            .expect("file overrides saved");
        assert_eq!(resolved.config.llm.url_base, "http://file.example/v1");
        assert_eq!(resolved.config.llm.model, "file-model");
        assert_eq!(
            resolved
                .environment
                .get("CUSTOM_LLM_KEY")
                .map(String::as_str),
            Some("saved-key"),
            "the saved key follows the configured key variable name"
        );
        assert_eq!(resolved.effective.url_base_source, ModelSource::File);
        assert_eq!(resolved.effective.model_source, ModelSource::File);
        assert_eq!(resolved.effective.key_source, ModelSource::Saved);
        assert!(resolved.effective.url_base_read_only);
        assert!(resolved.effective.model_read_only);
        assert!(!resolved.effective.key_read_only);

        let mut environment_config = base_config(&directory);
        environment_config.llm.url_base = "http://env.example/v1".to_owned();
        environment_config.llm.model = "env-model".to_owned();
        let environment_settings = settings_with(
            &directory,
            environment_config,
            LlmOverrides {
                url_base: Some(OverrideSource::Environment),
                model: Some(OverrideSource::Environment),
                key_env: None,
            },
            environment(&[("LLM_API_KEY", "env-key")]),
        );
        let resolved = environment_settings
            .resolve(Some(&saved))
            .expect("environment overrides everything");
        assert_eq!(resolved.config.llm.url_base, "http://env.example/v1");
        assert_eq!(resolved.config.llm.model, "env-model");
        assert_eq!(
            resolved.environment.get("LLM_API_KEY").map(String::as_str),
            Some("env-key")
        );
        assert_eq!(resolved.effective.key_source, ModelSource::Environment);
        assert!(resolved.effective.key_read_only);
        assert!(resolved.effective.url_base_read_only);
    }

    #[test]
    fn invalid_saved_model_is_refused_by_resolution() {
        let directory = temp_dir("invalid");
        let settings = settings_with(
            &directory,
            base_config(&directory),
            LlmOverrides::default(),
            environment(&[]),
        );
        let bad_scheme = SavedModel {
            url_base: "ftp://bad.example/v1".to_owned(),
            model: "model".to_owned(),
            encrypted_key: None,
        };
        let error = settings
            .resolve(Some(&bad_scheme))
            .expect_err("refuses a bad scheme");
        assert!(error.contains("llm.url_base"), "{error}");
        let missing_model = SavedModel {
            url_base: "http://saved.example/v1".to_owned(),
            model: String::new(),
            encrypted_key: None,
        };
        let error = settings
            .resolve(Some(&missing_model))
            .expect_err("refuses a missing model");
        assert!(error.contains("llm.model"), "{error}");
        let cleared = settings.resolve(None).expect("no saved model is valid");
        assert!(cleared.config.llm.url_base.is_empty());
        assert!(!cleared.effective.has_key);
        assert_eq!(cleared.effective.url_base_source, ModelSource::Default);
    }

    #[test]
    fn rollback_restores_previous_model_and_sanitizes_reason() {
        let directory = temp_dir("rollback");
        let settings = settings_with(
            &directory,
            base_config(&directory),
            LlmOverrides::default(),
            environment(&[]),
        );
        settings
            .save_model(input(
                "http://good.example/v1",
                "good-model",
                Some("previous-secret-key"),
            ))
            .expect("saves the previous settings");
        settings.confirm_reload(1);
        let good = settings.saved_model().expect("applied settings");
        settings
            .save_model(input(
                "ftp://bad.example/v1",
                "bad-model",
                Some("candidate-secret-key"),
            ))
            .expect("persists the candidate before reloading");
        settings.rollback_reload(
            2,
            "invalid llm.url_base with candidate-secret-key and previous-secret-key",
        );
        assert!(settings.pending_reload().is_none());
        assert_eq!(settings.saved_model(), Some(good.clone()));
        let raw = fs::read_to_string(managed_path(&directory)).expect("reads managed.json");
        let stored: ManagedFile = serde_json::from_str(&raw).expect("valid managed.json");
        assert_eq!(stored.model, Some(good.clone()));
        assert!(!raw.contains("candidate-secret-key"));
        assert!(!raw.contains("previous-secret-key"));
        let view = settings.view();
        let status = view.last_reload.expect("reload status");
        assert_eq!(status.generation, 2);
        assert!(!status.applied);
        let reason = status.reason.expect("rollback reason");
        assert!(!reason.contains("candidate-secret-key"), "{reason}");
        assert!(!reason.contains("previous-secret-key"), "{reason}");
        assert!(reason.contains("[hidden]"), "{reason}");
        let resolved = settings
            .resolve(Some(&good))
            .expect("previous still resolves");
        assert_eq!(
            resolved.environment.get("LLM_API_KEY").map(String::as_str),
            Some("previous-secret-key")
        );
    }

    #[test]
    fn second_save_is_refused_while_a_reload_is_pending() {
        let directory = temp_dir("pending");
        let settings = settings_with(
            &directory,
            base_config(&directory),
            LlmOverrides::default(),
            environment(&[]),
        );
        assert_eq!(
            settings
                .save_model(input("http://one.example/v1", "one", None))
                .expect("first save"),
            1
        );
        let error = settings
            .save_model(input("http://two.example/v1", "two", None))
            .expect_err("second save refused");
        assert!(matches!(error, SettingsError::ReloadInProgress));
        settings.confirm_reload(1);
        assert_eq!(
            settings
                .save_model(input("http://two.example/v1", "two", None))
                .expect("after confirmation"),
            2
        );
        assert_eq!(settings.generation(), 2);
    }

    #[test]
    fn new_refuses_saved_key_from_another_cipher_key() {
        let directory = temp_dir("other-cipher");
        let settings = settings_with(
            &directory,
            base_config(&directory),
            LlmOverrides::default(),
            environment(&[]),
        );
        settings
            .save_model(input("http://one.example/v1", "one", Some("saved-key")))
            .expect("saves");
        let error = InstanceSettings::new(
            directory.clone(),
            cipher("another-cipher-key"),
            base_config(&directory),
            LlmOverrides::default(),
            environment(&[]),
        )
        .expect_err("refuses a key it cannot open");
        assert!(
            error.contains("could not open the saved model key"),
            "{error}"
        );
        assert!(!error.contains("saved-key"), "{error}");
    }
}
