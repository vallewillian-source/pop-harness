use crate::local::child_env::{ChildEnvError, ChildEnvSecrets, LlmKeySecret, build_child_env};
use crate::local::config_file::{CONFIG_FILE_MODE, PophTomlInput, render_poph_toml};
use crate::local::paths::{ServerPaths, ServerPlatform};
use crate::local::port::{PortProbe, PortSelection, StdPortProbe, choose_port, is_allowed_port};
use crate::local::redact::redact_token_json;
use crate::local::secrets::{
    SecretsBackend, SecretsError, SecretsOptions, SecretsPatch, SecretsRecord, ensure_secrets,
    load_secrets, redact_secrets, update_secrets,
};
use crate::local::state::{read_local_server_state, write_file_atomic, write_local_server_state};
use crate::local::types::{
    DEFAULT_GLOBAL_TOKEN_LABEL, DEFAULT_LLM_KEY_ENV, LocalServerEnv, LocalServerState,
    PROVISION_STEP_IDS, ProvisionStepId, canonical_steps, format_iso_timestamp, now_epoch_ms,
};
use regex::Regex;
use serde::Serialize;
use serde_json::{Map, Value};
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, Command};
use tokio::sync::Notify;

pub const DEFAULT_MIN_FREE_DISK_BYTES: u64 = 1024 * 1024 * 1024;

pub const DEFAULT_COMMAND_TIMEOUT_MS: u64 = 120_000;

pub const DEFAULT_MODEL_TIMEOUT_MS: u64 = 1_800_000;

const MAX_CAPTURE_BYTES: usize = 4 * 1024 * 1024;

const MAX_OUTPUT_CHARS: usize = 16_000;

const MAX_ERROR_CHARS: usize = 2_000;

const TERMINATE_GRACE_MS: u64 = 500;

#[derive(Default)]
struct CancelInner {
    cancelled: AtomicBool,
    notify: Notify,
}

#[derive(Clone, Default)]
pub struct CancelToken {
    inner: Arc<CancelInner>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.inner.cancelled.store(true, Ordering::SeqCst);
        self.inner.notify.notify_waiters();
    }

    pub fn is_cancelled(&self) -> bool {
        self.inner.cancelled.load(Ordering::SeqCst)
    }

    pub async fn cancelled(&self) {
        loop {
            let notified = self.inner.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.is_cancelled() {
                return;
            }
            notified.await;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvisionOrganization {
    pub name: String,
    pub slug: Option<String>,
    pub department_name: Option<String>,
}

impl ProvisionOrganization {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            slug: None,
            department_name: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvisionLlm {
    pub url_base: String,
    pub model: String,
    pub api_key: Option<String>,
    pub key_env: Option<String>,
}

impl ProvisionLlm {
    pub fn new(url_base: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            url_base: url_base.into(),
            model: model.into(),
            api_key: None,
            key_env: None,
        }
    }

    pub fn with_api_key(mut self, api_key: impl Into<String>) -> Self {
        self.api_key = Some(api_key.into());
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ProvisionProgressStatus {
    Started,
    Completed,
    Skipped,
    Failed,
}

impl ProvisionProgressStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            ProvisionProgressStatus::Started => "started",
            ProvisionProgressStatus::Completed => "completed",
            ProvisionProgressStatus::Skipped => "skipped",
            ProvisionProgressStatus::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProvisionError {
    pub code: String,
    pub message: String,
    pub step: ProvisionStepId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvisionProgress {
    pub step: ProvisionStepId,
    pub status: ProvisionProgressStatus,
    pub output: String,
    pub error: Option<ProvisionError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvisionStepOutcome {
    pub step: ProvisionStepId,
    pub ok: bool,
    pub skipped: bool,
    pub cancelled: bool,
    pub output: String,
    pub error: Option<ProvisionError>,
    pub state: LocalServerState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvisionResult {
    pub ok: bool,
    pub cancelled: bool,
    pub failed_step: Option<ProvisionStepId>,
    pub error: Option<ProvisionError>,
    pub steps: Vec<ProvisionStepOutcome>,
    pub state: LocalServerState,
    pub secrets_backend: Option<SecretsBackend>,
    pub fallback_notice: bool,
}

pub type ProgressHandler = Arc<dyn Fn(&ProvisionProgress) + Send + Sync>;

pub type FreeDiskBytesFn = Arc<dyn Fn(&str) -> Option<u64> + Send + Sync>;

pub type ProvisionNowFn = Arc<dyn Fn() -> String + Send + Sync>;

#[derive(Clone)]
pub struct ProvisionOptions {
    pub paths: ServerPaths,
    pub poph_binary: String,
    pub platform: ServerPlatform,
    pub port: Option<u32>,
    pub organization: Option<ProvisionOrganization>,
    pub llm: Option<ProvisionLlm>,
    pub default_locale: Option<String>,
    pub skip_model: bool,
    pub parent_env: LocalServerEnv,
    pub secrets: SecretsOptions,
    pub signal: Option<CancelToken>,
    pub on_progress: Option<ProgressHandler>,
    pub min_free_disk_bytes: Option<u64>,
    pub now: Option<ProvisionNowFn>,
    pub command_timeout_ms: Option<u64>,
    pub model_timeout_ms: Option<u64>,
    pub free_disk_bytes: Option<FreeDiskBytesFn>,
    pub port_probe: Option<Arc<dyn PortProbe + Send + Sync>>,
}

impl ProvisionOptions {
    pub fn new(paths: ServerPaths, poph_binary: impl Into<String>) -> Self {
        Self {
            paths,
            poph_binary: poph_binary.into(),
            platform: ServerPlatform::current(),
            port: None,
            organization: None,
            llm: None,
            default_locale: None,
            skip_model: false,
            parent_env: LocalServerEnv::new(),
            secrets: SecretsOptions::file_only(),
            signal: None,
            on_progress: None,
            min_free_disk_bytes: None,
            now: None,
            command_timeout_ms: None,
            model_timeout_ms: None,
            free_disk_bytes: None,
            port_probe: None,
        }
    }

    pub fn with_platform(mut self, platform: ServerPlatform) -> Self {
        self.platform = platform;
        self
    }

    pub fn with_port(mut self, port: u32) -> Self {
        self.port = Some(port);
        self
    }

    pub fn with_organization(mut self, organization: ProvisionOrganization) -> Self {
        self.organization = Some(organization);
        self
    }

    pub fn with_llm(mut self, llm: ProvisionLlm) -> Self {
        self.llm = Some(llm);
        self
    }

    pub fn with_default_locale(mut self, locale: impl Into<String>) -> Self {
        self.default_locale = Some(locale.into());
        self
    }

    pub fn with_skip_model(mut self, skip_model: bool) -> Self {
        self.skip_model = skip_model;
        self
    }

    pub fn with_parent_env(mut self, parent_env: LocalServerEnv) -> Self {
        self.parent_env = parent_env;
        self
    }

    pub fn with_secrets(mut self, secrets: SecretsOptions) -> Self {
        self.secrets = secrets;
        self
    }

    pub fn with_signal(mut self, signal: CancelToken) -> Self {
        self.signal = Some(signal);
        self
    }

    pub fn with_on_progress(mut self, handler: ProgressHandler) -> Self {
        self.on_progress = Some(handler);
        self
    }

    pub fn with_min_free_disk_bytes(mut self, bytes: u64) -> Self {
        self.min_free_disk_bytes = Some(bytes);
        self
    }

    pub fn with_now(mut self, now: ProvisionNowFn) -> Self {
        self.now = Some(now);
        self
    }

    pub fn with_command_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.command_timeout_ms = Some(timeout_ms);
        self
    }

    pub fn with_model_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.model_timeout_ms = Some(timeout_ms);
        self
    }

    pub fn with_free_disk_bytes(mut self, probe: FreeDiskBytesFn) -> Self {
        self.free_disk_bytes = Some(probe);
        self
    }

    pub fn with_port_probe(mut self, probe: Arc<dyn PortProbe + Send + Sync>) -> Self {
        self.port_probe = Some(probe);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigFacts {
    pub port: Option<u32>,
    pub token_hash: Option<String>,
    pub token_label: Option<String>,
}

impl ConfigFacts {
    fn empty() -> Self {
        Self {
            port: None,
            token_hash: None,
            token_label: None,
        }
    }
}

struct CommandRun {
    stdout: String,
    stderr: String,
    exit_code: Option<i32>,
    timed_out: bool,
    aborted: bool,
    spawn_error: Option<String>,
}

impl CommandRun {
    fn empty() -> Self {
        Self {
            stdout: String::new(),
            stderr: String::new(),
            exit_code: None,
            timed_out: false,
            aborted: false,
            spawn_error: None,
        }
    }
}

struct RawCommandOutcome {
    run: CommandRun,
    output: String,
}

enum RawStepResult {
    Ok {
        skipped: bool,
        output: String,
    },
    Err {
        cancelled: bool,
        error: ProvisionError,
        output: String,
    },
}

struct StepContext<'a> {
    options: &'a ProvisionOptions,
    paths: &'a ServerPaths,
    platform: ServerPlatform,
    parent_env: &'a LocalServerEnv,
    now: Arc<dyn Fn() -> String + Send + Sync>,
    command_timeout_ms: u64,
    model_timeout_ms: u64,
    min_free_disk_bytes: u64,
    free_disk_bytes: FreeDiskBytesFn,
    port_probe: Arc<dyn PortProbe + Send + Sync>,
    state: LocalServerState,
}

fn non_empty(value: Option<&str>) -> Option<String> {
    let trimmed = value?.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn truncate_text(text: &str, limit: usize) -> String {
    let count = text.chars().count();
    if count <= limit {
        return text.to_string();
    }
    text.chars().skip(count - limit).collect()
}

static CONFIG_PORT_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^port[ \t]*=[ \t]*(\d+)[ \t]*$").expect("valid pattern"));

static CONFIG_TOKEN_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"global_tokens\s*=\s*\[\s*\{\s*label\s*=\s*"((?:[^"\\]|\\.)*)"\s*,\s*hash\s*=\s*"((?:[^"\\]|\\.)*)""#,
    )
    .expect("valid pattern")
});

static VERSION_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?)").expect("valid pattern"));

static SLUG_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9-]{3,64}$").expect("valid pattern"));

fn unescape_toml_string(raw: &str) -> String {
    serde_json::from_str::<String>(&format!("\"{raw}\"")).unwrap_or_else(|_| raw.to_string())
}

pub fn parse_config_facts(text: &str) -> ConfigFacts {
    let port = CONFIG_PORT_PATTERN
        .captures(text)
        .and_then(|captures| captures.get(1))
        .and_then(|matched| matched.as_str().parse::<u32>().ok());
    let Some(token_match) = CONFIG_TOKEN_PATTERN.captures(text) else {
        return ConfigFacts {
            port,
            token_hash: None,
            token_label: None,
        };
    };
    let label = unescape_toml_string(token_match.get(1).map(|m| m.as_str()).unwrap_or(""));
    let hash = unescape_toml_string(token_match.get(2).map(|m| m.as_str()).unwrap_or(""));
    ConfigFacts {
        port,
        token_hash: if hash.is_empty() { None } else { Some(hash) },
        token_label: if label.is_empty() { None } else { Some(label) },
    }
}

fn read_config_facts_from_path(config_path: &str) -> ConfigFacts {
    match fs::read_to_string(config_path) {
        Ok(text) => parse_config_facts(&text),
        Err(_) => ConfigFacts::empty(),
    }
}

pub fn apply_token_hash(text: &str, hash: &str, label: &str) -> String {
    let normalized = text.replace("\r\n", "\n");
    let mut kept: Vec<String> = Vec::new();
    let mut skipping = false;
    for line in normalized.split('\n') {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            skipping = trimmed == "[admin]";
        }
        if !skipping {
            kept.push(line.to_string());
        }
    }
    while kept.last().is_some_and(|line| line.is_empty()) {
        kept.pop();
    }
    let block = [
        "[admin]".to_string(),
        "global_tokens = [".to_string(),
        format!(
            "  {{ label = {}, hash = {} }},",
            crate::local::config_file::toml_string(label),
            crate::local::config_file::toml_string(hash)
        ),
        "]".to_string(),
    ];
    let mut lines = kept;
    lines.push(String::new());
    lines.extend(block);
    format!("{}\n", lines.join("\n"))
}

fn strip_latin_marks(character: char) -> Option<char> {
    let mapped = match character {
        '\u{00C0}'..='\u{00C5}' | '\u{00E0}'..='\u{00E5}' => 'a',
        '\u{00C7}' | '\u{00E7}' => 'c',
        '\u{00C8}'..='\u{00CB}' | '\u{00E8}'..='\u{00EB}' => 'e',
        '\u{00CC}'..='\u{00CF}' | '\u{00EC}'..='\u{00EF}' => 'i',
        '\u{00D1}' | '\u{00F1}' => 'n',
        '\u{00D2}'..='\u{00D6}' | '\u{00F2}'..='\u{00F6}' => 'o',
        '\u{00D9}'..='\u{00DC}' | '\u{00F9}'..='\u{00FC}' => 'u',
        '\u{00DD}' | '\u{00FD}' | '\u{00FF}' => 'y',
        '\u{0100}'..='\u{0105}' => 'a',
        '\u{0106}'..='\u{010D}' => 'c',
        '\u{010E}'..='\u{0111}' => 'd',
        '\u{0112}'..='\u{011B}' => 'e',
        '\u{011C}'..='\u{0123}' => 'g',
        '\u{0124}'..='\u{0127}' => 'h',
        '\u{0128}'..='\u{0131}' => 'i',
        '\u{0134}'..='\u{0135}' => 'j',
        '\u{0136}'..='\u{0138}' => 'k',
        '\u{0139}'..='\u{013E}' => 'l',
        '\u{0143}'..='\u{0148}' => 'n',
        '\u{014C}'..='\u{0151}' => 'o',
        '\u{0154}'..='\u{0159}' => 'r',
        '\u{015A}'..='\u{0161}' => 's',
        '\u{0162}'..='\u{0167}' => 't',
        '\u{0168}'..='\u{0173}' => 'u',
        '\u{0174}'..='\u{0175}' => 'w',
        '\u{0176}'..='\u{0178}' => 'y',
        '\u{0179}'..='\u{017E}' => 'z',
        _ => return None,
    };
    Some(mapped)
}

pub fn derive_organization_slug(name: &str) -> String {
    let mut lowered = String::new();
    for character in name.chars() {
        let base = strip_latin_marks(character).unwrap_or(character);
        for lowered_char in base.to_lowercase() {
            lowered.push(lowered_char);
        }
    }
    let mut slug = String::new();
    let mut last_hyphen = false;
    for character in lowered.chars() {
        if character.is_ascii_lowercase() || character.is_ascii_digit() {
            slug.push(character);
            last_hyphen = false;
        } else if !last_hyphen && !slug.is_empty() {
            slug.push('-');
            last_hyphen = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.len() > 64 {
        slug.truncate(64);
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    slug
}

pub fn is_valid_organization_slug(slug: &str) -> bool {
    SLUG_PATTERN.is_match(slug)
}

#[cfg(unix)]
pub fn default_free_disk_bytes(directory: &str) -> Option<u64> {
    rustix::fs::statvfs(directory)
        .ok()
        .map(|stats| stats.f_bavail.saturating_mul(stats.f_bsize))
}

#[cfg(not(unix))]
pub fn default_free_disk_bytes(_directory: &str) -> Option<u64> {
    None
}

fn is_executable_file(path: &str) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn create_private_dir(path: &str) -> std::io::Result<()> {
    if path.is_empty() {
        return Ok(());
    }
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

fn ensure_directories(paths: &ServerPaths) -> std::io::Result<()> {
    create_private_dir(&paths.server_dir)?;
    create_private_dir(&paths.data_dir)?;
    create_private_dir(&paths.logs_dir)?;
    Ok(())
}

fn normalized_api_key(options: &ProvisionOptions) -> Option<String> {
    options
        .llm
        .as_ref()
        .and_then(|llm| non_empty(llm.api_key.as_deref()))
}

fn key_env_name(options: &ProvisionOptions) -> String {
    options
        .llm
        .as_ref()
        .and_then(|llm| non_empty(llm.key_env.as_deref()))
        .unwrap_or_else(|| DEFAULT_LLM_KEY_ENV.to_string())
}

fn default_locale(options: &ProvisionOptions) -> String {
    non_empty(options.default_locale.as_deref()).unwrap_or_else(|| "en-US".to_string())
}

fn build_env_for(
    ctx: &StepContext<'_>,
    record: &SecretsRecord,
) -> Result<LocalServerEnv, ChildEnvError> {
    let api_key = normalized_api_key(ctx.options);
    let llm_value = api_key.or_else(|| record.llm_key.clone());
    let llm_key = llm_value.map(|value| LlmKeySecret {
        env_name: Some(key_env_name(ctx.options)),
        value: Some(value),
    });
    build_child_env(
        ctx.parent_env,
        ctx.platform,
        &ChildEnvSecrets {
            cipher_key: record.cipher_key.clone(),
            llm_key,
        },
    )
}

fn redact_for(
    ctx: &StepContext<'_>,
    record: Option<&SecretsRecord>,
    text: &str,
    extra: &[&str],
) -> String {
    let mut values: Vec<String> = Vec::new();
    if let Some(record) = record {
        values.push(record.cipher_key.clone());
        if let Some(llm_key) = &record.llm_key {
            values.push(llm_key.clone());
        }
        if let Some(admin_token) = &record.admin_token {
            values.push(admin_token.clone());
        }
    }
    if let Some(api_key) = normalized_api_key(ctx.options) {
        values.push(api_key);
    }
    for value in extra {
        if !value.is_empty() {
            values.push((*value).to_string());
        }
    }
    redact_secrets(text, &values)
}

fn step_error(step: ProvisionStepId, code: &str, message: &str) -> ProvisionError {
    ProvisionError {
        code: code.to_string(),
        message: truncate_text(message, MAX_ERROR_CHARS),
        step,
    }
}

fn failure(step: ProvisionStepId, code: &str, message: &str) -> RawStepResult {
    RawStepResult::Err {
        cancelled: code == "cancelled",
        error: step_error(step, code, message),
        output: String::new(),
    }
}

fn failure_with_output(
    step: ProvisionStepId,
    code: &str,
    message: &str,
    output: &str,
) -> RawStepResult {
    RawStepResult::Err {
        cancelled: code == "cancelled",
        error: step_error(step, code, message),
        output: truncate_text(output, MAX_OUTPUT_CHARS),
    }
}

fn spawn_error_code(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::NotFound => "ENOENT".to_string(),
        std::io::ErrorKind::PermissionDenied => "EACCES".to_string(),
        _ => "spawn_error".to_string(),
    }
}

async fn read_capture<R: AsyncRead + Unpin>(reader: Option<R>) -> String {
    let Some(mut reader) = reader else {
        return String::new();
    };
    let mut buffer: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) => break,
            Ok(count) => {
                if buffer.len() < MAX_CAPTURE_BYTES {
                    let take = (MAX_CAPTURE_BYTES - buffer.len()).min(count);
                    buffer.extend_from_slice(&chunk[..take]);
                }
            }
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&buffer).into_owned()
}

#[cfg(unix)]
fn send_signal(pid: Option<u32>, signal: rustix::process::Signal) {
    if let Some(pid) = pid
        && let Some(pid) = rustix::process::Pid::from_raw(pid as i32)
    {
        let _ = rustix::process::kill_process(pid, signal);
    }
}

#[cfg(not(unix))]
fn send_signal(_pid: Option<u32>, _signal: ()) {}

#[cfg(unix)]
async fn terminate_and_wait(
    pid: Option<u32>,
    receiver: &mut tokio::sync::oneshot::Receiver<std::io::Result<std::process::ExitStatus>>,
) -> Option<std::io::Result<std::process::ExitStatus>> {
    send_signal(pid, rustix::process::Signal::TERM);
    match tokio::time::timeout(Duration::from_millis(TERMINATE_GRACE_MS), &mut *receiver).await {
        Ok(result) => result.ok(),
        Err(_) => {
            send_signal(pid, rustix::process::Signal::KILL);
            receiver.await.ok()
        }
    }
}

#[cfg(not(unix))]
async fn terminate_and_wait(
    _pid: Option<u32>,
    receiver: &mut tokio::sync::oneshot::Receiver<std::io::Result<std::process::ExitStatus>>,
) -> Option<std::io::Result<std::process::ExitStatus>> {
    receiver.await.ok()
}

async fn run_poph(
    binary: &str,
    args: &[String],
    cwd: &str,
    env: &LocalServerEnv,
    timeout_ms: Option<u64>,
    signal: Option<&CancelToken>,
) -> CommandRun {
    if signal.is_some_and(CancelToken::is_cancelled) {
        return CommandRun {
            aborted: true,
            ..CommandRun::empty()
        };
    }
    let mut command = Command::new(binary);
    command
        .args(args)
        .current_dir(cwd)
        .env_clear()
        .envs(env)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(false);
    let mut child: Child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return CommandRun {
                spawn_error: Some(spawn_error_code(&error)),
                ..CommandRun::empty()
            };
        }
    };
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stdout_task = tokio::spawn(read_capture(stdout));
    let stderr_task = tokio::spawn(read_capture(stderr));
    let pid = child.id();
    let (status_tx, mut status_rx) = tokio::sync::oneshot::channel();
    let wait_task = tokio::spawn(async move {
        let status = child.wait().await;
        let _ = status_tx.send(status);
    });
    let mut timed_out = false;
    let mut aborted = false;
    let status = {
        let timeout_future = async {
            match timeout_ms {
                Some(ms) if ms > 0 => tokio::time::sleep(Duration::from_millis(ms)).await,
                _ => std::future::pending::<()>().await,
            }
        };
        let cancel_future = async {
            match signal {
                Some(token) => token.cancelled().await,
                None => std::future::pending::<()>().await,
            }
        };
        tokio::pin!(timeout_future);
        tokio::pin!(cancel_future);
        tokio::select! {
            result = &mut status_rx => result.ok(),
            _ = &mut timeout_future => {
                timed_out = true;
                terminate_and_wait(pid, &mut status_rx).await
            }
            _ = &mut cancel_future => {
                aborted = true;
                terminate_and_wait(pid, &mut status_rx).await
            }
        }
    };
    let stdout = stdout_task.await.unwrap_or_default();
    let stderr = stderr_task.await.unwrap_or_default();
    let _ = wait_task.await;
    let exit_code = match status {
        Some(Ok(status)) => status.code(),
        _ => None,
    };
    CommandRun {
        stdout,
        stderr,
        exit_code,
        timed_out,
        aborted,
        spawn_error: None,
    }
}

fn join_run_output(run: &CommandRun) -> String {
    let parts: Vec<&str> = [run.stdout.trim(), run.stderr.trim()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect();
    parts.join("\n")
}

async fn run_raw_command(
    ctx: &StepContext<'_>,
    record: &SecretsRecord,
    env: &LocalServerEnv,
    args: &[String],
    timeout_ms: u64,
) -> RawCommandOutcome {
    let run = run_poph(
        &ctx.options.poph_binary,
        args,
        &ctx.paths.server_dir,
        env,
        Some(timeout_ms),
        ctx.options.signal.as_ref(),
    )
    .await;
    let output = redact_for(ctx, Some(record), &join_run_output(&run), &[]);
    RawCommandOutcome { run, output }
}

fn command_failure(
    ctx: &StepContext<'_>,
    record: &SecretsRecord,
    step: ProvisionStepId,
    raw: &RawCommandOutcome,
    label: &str,
    extra_secrets: &[&str],
) -> RawStepResult {
    let run = &raw.run;
    let output = redact_for(ctx, Some(record), &raw.output, extra_secrets);
    if run.aborted {
        return failure_with_output(step, "cancelled", "provisioning cancelled", &output);
    }
    if let Some(code) = &run.spawn_error {
        return failure_with_output(
            step,
            "binary_unavailable",
            &format!("could not start poph: {code}"),
            &output,
        );
    }
    if run.timed_out {
        return failure_with_output(step, "timeout", &format!("{label} timed out"), &output);
    }
    if run.exit_code != Some(0) {
        return failure_with_output(
            step,
            "command_failed",
            &format!(
                "{label} failed with exit code {}: {output}",
                run.exit_code
                    .map(|code| code.to_string())
                    .unwrap_or_else(|| "unknown".to_string())
            ),
            &output,
        );
    }
    failure_with_output(
        step,
        "command_failed",
        &format!("{label} failed: {output}"),
        &output,
    )
}

fn parse_json_object(text: &str) -> Option<Map<String, Value>> {
    match serde_json::from_str::<Value>(text.trim()) {
        Ok(Value::Object(map)) => Some(map),
        _ => None,
    }
}

enum JsonCommandOutcome {
    Ok { output: String },
    Err(RawStepResult),
}

async fn run_json_command(
    ctx: &StepContext<'_>,
    record: &SecretsRecord,
    env: &LocalServerEnv,
    step: ProvisionStepId,
    args: &[String],
    timeout_ms: u64,
    label: &str,
) -> JsonCommandOutcome {
    let raw = run_raw_command(ctx, record, env, args, timeout_ms).await;
    let run = &raw.run;
    if run.aborted || run.spawn_error.is_some() || run.timed_out || run.exit_code != Some(0) {
        return JsonCommandOutcome::Err(command_failure(ctx, record, step, &raw, label, &[]));
    }
    let parsed = parse_json_object(&run.stdout);
    let valid = parsed
        .as_ref()
        .is_some_and(|map| map.get("report_version").and_then(Value::as_u64) == Some(1));
    if !valid {
        return JsonCommandOutcome::Err(failure_with_output(
            step,
            "invalid_output",
            &format!("{label} did not answer the expected JSON report"),
            &raw.output,
        ));
    }
    JsonCommandOutcome::Ok { output: raw.output }
}

fn secrets_error_failure(step: ProvisionStepId, error: &SecretsError) -> RawStepResult {
    failure(step, error.code.as_str(), &error.message)
}

fn ensure_secrets_for_step(
    ctx: &StepContext<'_>,
    step: ProvisionStepId,
) -> Result<SecretsRecord, RawStepResult> {
    let default_key = normalized_api_key(ctx.options);
    match ensure_secrets(
        Path::new(&ctx.paths.secrets_path),
        &ctx.options.secrets,
        default_key.as_deref(),
    ) {
        Ok(ensured) => Ok(ensured.record),
        Err(error) => Err(secrets_error_failure(step, &error)),
    }
}

fn env_for_step(
    ctx: &StepContext<'_>,
    record: &SecretsRecord,
    step: ProvisionStepId,
) -> Result<LocalServerEnv, RawStepResult> {
    build_env_for(ctx, record).map_err(|error| {
        let message = redact_for(ctx, Some(record), &error.to_string(), &[]);
        failure(step, "unexpected_error", &message)
    })
}

fn parse_poph_version(output: &str) -> Option<String> {
    VERSION_PATTERN
        .captures(output)
        .and_then(|captures| captures.get(1))
        .map(|matched| matched.as_str().to_string())
}

fn random_hex(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    if getrandom::fill(&mut buffer).is_err() {
        return "0".repeat(bytes * 2);
    }
    let mut out = String::with_capacity(bytes * 2);
    for byte in buffer {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

async fn run_check(ctx: &mut StepContext<'_>) -> RawStepResult {
    let step = ProvisionStepId::Check;
    if ensure_directories(ctx.paths).is_err() {
        return failure(step, "write_failed", "could not prepare the server folders");
    }
    let record = match ensure_secrets_for_step(ctx, step) {
        Ok(record) => record,
        Err(result) => return result,
    };
    if !is_executable_file(&ctx.options.poph_binary) {
        return failure(
            step,
            "binary_unavailable",
            &format!("poph binary is not executable: {}", ctx.options.poph_binary),
        );
    }
    let env = match env_for_step(ctx, &record, step) {
        Ok(env) => env,
        Err(result) => return result,
    };
    let version_args = vec![
        "--config".to_string(),
        ctx.paths.config_path.clone(),
        "--version".to_string(),
    ];
    let version_run = run_poph(
        &ctx.options.poph_binary,
        &version_args,
        &ctx.paths.server_dir,
        &env,
        Some(ctx.command_timeout_ms),
        ctx.options.signal.as_ref(),
    )
    .await;
    let version_raw = RawCommandOutcome {
        output: redact_for(ctx, Some(&record), &join_run_output(&version_run), &[]),
        run: version_run,
    };
    if version_raw.run.aborted
        || version_raw.run.spawn_error.is_some()
        || version_raw.run.timed_out
        || version_raw.run.exit_code != Some(0)
    {
        return command_failure(ctx, &record, step, &version_raw, "poph --version", &[]);
    }
    let Some(version) = parse_poph_version(&version_raw.run.stdout) else {
        return failure_with_output(
            step,
            "invalid_output",
            "poph --version did not report a version",
            &version_raw.output,
        );
    };
    ctx.state.version = Some(version);
    let mut outputs = vec![version_raw.output];
    if Path::new(&ctx.paths.config_path).exists() {
        let doctor_args = vec![
            "--config".to_string(),
            ctx.paths.config_path.clone(),
            "doctor".to_string(),
            "--json".to_string(),
        ];
        let doctor_run = run_poph(
            &ctx.options.poph_binary,
            &doctor_args,
            &ctx.paths.server_dir,
            &env,
            Some(ctx.command_timeout_ms),
            ctx.options.signal.as_ref(),
        )
        .await;
        let doctor_raw = RawCommandOutcome {
            output: redact_for(ctx, Some(&record), &join_run_output(&doctor_run), &[]),
            run: doctor_run,
        };
        if doctor_raw.run.aborted
            || doctor_raw.run.spawn_error.is_some()
            || doctor_raw.run.timed_out
        {
            return command_failure(ctx, &record, step, &doctor_raw, "poph doctor", &[]);
        }
        let parsed = parse_json_object(&doctor_raw.run.stdout);
        let valid = parsed
            .as_ref()
            .is_some_and(|map| map.get("report_version").and_then(Value::as_u64) == Some(1));
        if !valid {
            return failure_with_output(
                step,
                "invalid_output",
                "poph doctor did not answer the expected JSON report",
                &doctor_raw.output,
            );
        }
        outputs.push(doctor_raw.output);
    }
    let free_bytes = match (ctx.free_disk_bytes)(&ctx.paths.server_dir) {
        Some(bytes) => bytes,
        None => {
            return failure(
                step,
                "disk_check_failed",
                "could not read the free disk space",
            );
        }
    };
    if free_bytes < ctx.min_free_disk_bytes {
        return failure(
            step,
            "insufficient_disk",
            &format!(
                "at least {} bytes of free disk space are required",
                ctx.min_free_disk_bytes
            ),
        );
    }
    let probe_path = format!(
        "{}/.write-probe-{}-{}",
        ctx.paths.server_dir.trim_end_matches('/'),
        std::process::id(),
        random_hex(6)
    );
    let probe_result = {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(&probe_path).and_then(|mut file| {
            file.write_all(b"ok")?;
            file.sync_all()
        })
    };
    let _ = fs::remove_file(&probe_path);
    if probe_result.is_err() {
        return failure(
            step,
            "data_folder_unwritable",
            "the server folder is not writable",
        );
    }
    let facts = read_config_facts_from_path(&ctx.paths.config_path);
    let preferred = ctx.options.port.or(ctx.state.port).or(facts.port);
    let selection = choose_port(preferred, ctx.port_probe.as_ref());
    let port = match selection {
        PortSelection::Free { port } => port,
        PortSelection::NoFreePort { message } => return failure(step, "no_free_port", &message),
    };
    ctx.state.port = Some(port as u32);
    outputs.push(format!("port = {port}"));
    RawStepResult::Ok {
        skipped: false,
        output: truncate_text(&outputs.join("\n"), MAX_OUTPUT_CHARS),
    }
}

async fn run_config(ctx: &mut StepContext<'_>) -> RawStepResult {
    let step = ProvisionStepId::Config;
    if ensure_directories(ctx.paths).is_err() {
        return failure(step, "write_failed", "could not prepare the server folders");
    }
    let mut record = match ensure_secrets_for_step(ctx, step) {
        Ok(record) => record,
        Err(result) => return result,
    };
    let api_key = normalized_api_key(ctx.options);
    if let Some(api_key) = &api_key
        && record.llm_key.as_deref() != Some(api_key.as_str())
    {
        match update_secrets(
            Path::new(&ctx.paths.secrets_path),
            &SecretsPatch::new().with_llm_key(Some(api_key)),
            &ctx.options.secrets,
        ) {
            Ok(updated) => record = updated.record,
            Err(error) => return failure(step, error.code.as_str(), &error.message),
        }
    }
    let facts = read_config_facts_from_path(&ctx.paths.config_path);
    let preferred = ctx.state.port.or(ctx.options.port).or(facts.port);
    let selection = choose_port(preferred, ctx.port_probe.as_ref());
    let port = match selection {
        PortSelection::Free { port } => port,
        PortSelection::NoFreePort { message } => return failure(step, "no_free_port", &message),
    };
    ctx.state.port = Some(port as u32);
    let llm_input = ctx
        .options
        .llm
        .as_ref()
        .map(|llm| crate::local::types::LlmProviderInput {
            url_base: llm.url_base.clone(),
            model: llm.model.clone(),
            key_env: Some(key_env_name(ctx.options)),
        });
    let rendered = render_poph_toml(&PophTomlInput {
        address: None,
        port,
        data_directory: ctx.paths.data_dir.clone(),
        default_locale: default_locale(ctx.options),
        llm: llm_input,
        global_token_hash: facts.token_hash,
        global_token_label: Some(
            facts
                .token_label
                .unwrap_or_else(|| DEFAULT_GLOBAL_TOKEN_LABEL.to_string()),
        ),
    });
    if write_file_atomic(
        Path::new(&ctx.paths.config_path),
        &rendered,
        CONFIG_FILE_MODE,
    )
    .is_err()
    {
        return failure(
            step,
            "write_failed",
            &format!("could not write {}", ctx.paths.config_path),
        );
    }
    if ctx
        .options
        .signal
        .as_ref()
        .is_some_and(CancelToken::is_cancelled)
    {
        return failure(step, "cancelled", "provisioning cancelled");
    }
    RawStepResult::Ok {
        skipped: false,
        output: redact_for(
            ctx,
            Some(&record),
            &format!("poph.toml written with port {port}"),
            &[],
        ),
    }
}

async fn run_migrate(ctx: &mut StepContext<'_>) -> RawStepResult {
    let step = ProvisionStepId::Migrate;
    if !Path::new(&ctx.paths.config_path).exists() {
        return failure(step, "missing_config", "run the config step first");
    }
    let record = match ensure_secrets_for_step(ctx, step) {
        Ok(record) => record,
        Err(result) => return result,
    };
    let env = match env_for_step(ctx, &record, step) {
        Ok(env) => env,
        Err(result) => return result,
    };
    let args = vec![
        "--config".to_string(),
        ctx.paths.config_path.clone(),
        "migrate".to_string(),
        "--json".to_string(),
    ];
    match run_json_command(
        ctx,
        &record,
        &env,
        step,
        &args,
        ctx.command_timeout_ms,
        "poph migrate",
    )
    .await
    {
        JsonCommandOutcome::Ok { output } => RawStepResult::Ok {
            skipped: false,
            output,
        },
        JsonCommandOutcome::Err(result) => result,
    }
}

async fn run_model(ctx: &mut StepContext<'_>) -> RawStepResult {
    let step = ProvisionStepId::Model;
    if ctx.options.skip_model {
        return RawStepResult::Ok {
            skipped: true,
            output: "search model installation skipped by choice".to_string(),
        };
    }
    if !Path::new(&ctx.paths.config_path).exists() {
        return failure(step, "missing_config", "run the config step first");
    }
    let record = match ensure_secrets_for_step(ctx, step) {
        Ok(record) => record,
        Err(result) => return result,
    };
    let env = match env_for_step(ctx, &record, step) {
        Ok(env) => env,
        Err(result) => return result,
    };
    let args = vec![
        "--config".to_string(),
        ctx.paths.config_path.clone(),
        "model".to_string(),
        "install".to_string(),
        "--json".to_string(),
    ];
    match run_json_command(
        ctx,
        &record,
        &env,
        step,
        &args,
        ctx.model_timeout_ms,
        "poph model install",
    )
    .await
    {
        JsonCommandOutcome::Ok { output } => RawStepResult::Ok {
            skipped: false,
            output,
        },
        JsonCommandOutcome::Err(result) => result,
    }
}

fn extract_token_value(parsed: &Map<String, Value>) -> Option<String> {
    if let Some(Value::String(direct)) = parsed.get("token_value")
        && !direct.is_empty()
    {
        return Some(direct.clone());
    }
    for (key, value) in parsed {
        if key.ends_with("_token")
            && let Value::String(text) = value
            && !text.is_empty()
        {
            return Some(text.clone());
        }
    }
    None
}

async fn run_token(ctx: &mut StepContext<'_>) -> RawStepResult {
    let step = ProvisionStepId::Token;
    if !Path::new(&ctx.paths.config_path).exists() {
        return failure(step, "missing_config", "run the config step first");
    }
    let mut record = match ensure_secrets_for_step(ctx, step) {
        Ok(record) => record,
        Err(result) => return result,
    };
    let facts = read_config_facts_from_path(&ctx.paths.config_path);
    if facts.token_hash.is_some() && record.admin_token.is_some() {
        return RawStepResult::Ok {
            skipped: true,
            output: redact_for(
                ctx,
                Some(&record),
                "existing token hash found; token step skipped",
                &[],
            ),
        };
    }
    let env = match env_for_step(ctx, &record, step) {
        Ok(env) => env,
        Err(result) => return result,
    };
    let args = vec![
        "--config".to_string(),
        ctx.paths.config_path.clone(),
        "token".to_string(),
        "global".to_string(),
        "--label".to_string(),
        DEFAULT_GLOBAL_TOKEN_LABEL.to_string(),
        "--json".to_string(),
    ];
    let raw = run_raw_command(ctx, &record, &env, &args, ctx.command_timeout_ms).await;
    let run = &raw.run;
    if run.aborted || run.spawn_error.is_some() || run.timed_out || run.exit_code != Some(0) {
        let redacted = redact_token_json(&redact_for(ctx, Some(&record), &raw.output, &[]));
        let failed_raw = RawCommandOutcome {
            run: raw.run,
            output: redacted,
        };
        return command_failure(ctx, &record, step, &failed_raw, "poph token global", &[]);
    }
    let parsed = parse_json_object(&run.stdout);
    let valid = parsed
        .as_ref()
        .is_some_and(|map| map.get("report_version").and_then(Value::as_u64) == Some(1));
    let Some(parsed) = parsed.filter(|_| valid) else {
        return failure_with_output(
            step,
            "invalid_output",
            "poph token global did not answer the expected JSON report",
            &redact_token_json(&raw.output),
        );
    };
    let token_value = extract_token_value(&parsed);
    let hash = parsed
        .get("hash")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(|value| value.to_string());
    let (Some(token_value), Some(hash)) = (token_value, hash) else {
        return failure_with_output(
            step,
            "invalid_output",
            "poph token global did not return the token value and hash",
            &redact_token_json(&raw.output),
        );
    };
    let output = redact_for(
        ctx,
        Some(&record),
        &redact_token_json(&raw.output),
        &[token_value.as_str()],
    );
    let updated = match update_secrets(
        Path::new(&ctx.paths.secrets_path),
        &SecretsPatch::new().with_admin_token(Some(&token_value)),
        &ctx.options.secrets,
    ) {
        Ok(updated) => updated,
        Err(error) => {
            return failure_with_output(step, error.code.as_str(), &error.message, &output);
        }
    };
    record = updated.record;
    let current_text = match fs::read_to_string(&ctx.paths.config_path) {
        Ok(text) => text,
        Err(_) => {
            return failure_with_output(
                step,
                "missing_config",
                "could not read poph.toml",
                &output,
            );
        }
    };
    let next_text = apply_token_hash(&current_text, &hash, DEFAULT_GLOBAL_TOKEN_LABEL);
    if write_file_atomic(
        Path::new(&ctx.paths.config_path),
        &next_text,
        CONFIG_FILE_MODE,
    )
    .is_err()
    {
        return failure_with_output(step, "write_failed", "could not write poph.toml", &output);
    }
    RawStepResult::Ok {
        skipped: false,
        output: redact_for(ctx, Some(&record), &output, &[token_value.as_str()]),
    }
}

fn department_exists_in(list: &[Value], department_name: &str) -> bool {
    let lowered = department_name.to_lowercase();
    list.iter().any(|item| {
        item.get("name")
            .and_then(Value::as_str)
            .is_some_and(|name| name.to_lowercase() == lowered)
    })
}

fn args_with(prefix: &[&str], rest: &[&str]) -> Vec<String> {
    prefix
        .iter()
        .chain(rest.iter())
        .map(|value| (*value).to_string())
        .collect()
}

async fn run_organization(ctx: &mut StepContext<'_>) -> RawStepResult {
    let step = ProvisionStepId::Organization;
    if !Path::new(&ctx.paths.config_path).exists() {
        return failure(step, "missing_config", "run the config step first");
    }
    let Some(organization) = ctx.options.organization.as_ref() else {
        return failure(
            step,
            "invalid_organization",
            "organization settings are required",
        );
    };
    let name = organization.name.trim().to_string();
    if name.is_empty() {
        return failure(
            step,
            "invalid_organization",
            "organization name is required",
        );
    }
    let slug =
        non_empty(organization.slug.as_deref()).unwrap_or_else(|| derive_organization_slug(&name));
    if !is_valid_organization_slug(&slug) {
        return failure(step, "invalid_organization", "invalid organization slug");
    }
    let department_name =
        non_empty(organization.department_name.as_deref()).unwrap_or_else(|| "Support".to_string());
    let record = match ensure_secrets_for_step(ctx, step) {
        Ok(record) => record,
        Err(result) => return result,
    };
    let env = match env_for_step(ctx, &record, step) {
        Ok(env) => env,
        Err(result) => return result,
    };
    let mut outputs: Vec<String> = Vec::new();
    let config_path = ctx.paths.config_path.clone();
    let show_args = args_with(
        &["--config", &config_path, "--offline", "org", "show"],
        &[&slug, "--json"],
    );
    let show_raw = run_raw_command(ctx, &record, &env, &show_args, ctx.command_timeout_ms).await;
    if show_raw.run.aborted {
        return command_failure(ctx, &record, step, &show_raw, "poph org show", &[]);
    }
    if show_raw.run.spawn_error.is_some() || show_raw.run.timed_out {
        return command_failure(ctx, &record, step, &show_raw, "poph org show", &[]);
    }
    let mut org_exists = false;
    if show_raw.run.exit_code == Some(0) {
        let parsed = parse_json_object(&show_raw.run.stdout);
        let valid = parsed
            .as_ref()
            .is_some_and(|map| map.get("report_version").and_then(Value::as_u64) == Some(1));
        if !valid {
            return failure_with_output(
                step,
                "invalid_output",
                "poph org show did not answer the expected JSON report",
                &show_raw.output,
            );
        }
        org_exists = true;
        outputs.push(show_raw.output.clone());
    }
    if !org_exists {
        let create_args = args_with(
            &["--config", &config_path, "--offline", "org", "create"],
            &["--name", &name, "--slug", &slug, "--json"],
        );
        let create_raw =
            run_raw_command(ctx, &record, &env, &create_args, ctx.command_timeout_ms).await;
        if create_raw.run.aborted
            || create_raw.run.spawn_error.is_some()
            || create_raw.run.timed_out
            || create_raw.run.exit_code != Some(0)
        {
            let recheck =
                run_raw_command(ctx, &record, &env, &show_args, ctx.command_timeout_ms).await;
            if recheck.run.exit_code == Some(0)
                && recheck.run.spawn_error.is_none()
                && !recheck.run.timed_out
            {
                org_exists = true;
                outputs.push(recheck.output);
            } else {
                return command_failure(ctx, &record, step, &create_raw, "poph org create", &[]);
            }
        } else {
            let parsed = parse_json_object(&create_raw.run.stdout);
            let valid = parsed
                .as_ref()
                .is_some_and(|map| map.get("report_version").and_then(Value::as_u64) == Some(1));
            if !valid {
                return failure_with_output(
                    step,
                    "invalid_output",
                    "poph org create did not answer the expected JSON report",
                    &create_raw.output,
                );
            }
            outputs.push(create_raw.output);
        }
    }
    let list_args = args_with(
        &["--config", &config_path, "--offline", "--org", &slug],
        &["department", "list", "--json"],
    );
    let list_raw = run_raw_command(ctx, &record, &env, &list_args, ctx.command_timeout_ms).await;
    if list_raw.run.aborted
        || list_raw.run.spawn_error.is_some()
        || list_raw.run.timed_out
        || list_raw.run.exit_code != Some(0)
    {
        return command_failure(ctx, &record, step, &list_raw, "poph department list", &[]);
    }
    let list_parsed = parse_json_object(&list_raw.run.stdout);
    let departments = list_parsed
        .as_ref()
        .filter(|map| map.get("report_version").and_then(Value::as_u64) == Some(1))
        .and_then(|map| map.get("departments"))
        .and_then(Value::as_array);
    let Some(departments) = departments else {
        return failure_with_output(
            step,
            "invalid_output",
            "poph department list did not answer the expected JSON report",
            &list_raw.output,
        );
    };
    let mut department_exists = department_exists_in(departments, &department_name);
    if !department_exists {
        let create_dept_args = args_with(
            &["--config", &config_path, "--offline", "--org", &slug],
            &["department", "create", "--name", &department_name, "--json"],
        );
        let create_dept_raw = run_raw_command(
            ctx,
            &record,
            &env,
            &create_dept_args,
            ctx.command_timeout_ms,
        )
        .await;
        if create_dept_raw.run.aborted
            || create_dept_raw.run.spawn_error.is_some()
            || create_dept_raw.run.timed_out
            || create_dept_raw.run.exit_code != Some(0)
        {
            let relist =
                run_raw_command(ctx, &record, &env, &list_args, ctx.command_timeout_ms).await;
            let relist_parsed = parse_json_object(&relist.run.stdout);
            let relist_departments = relist_parsed
                .as_ref()
                .and_then(|map| map.get("departments"))
                .and_then(Value::as_array);
            if relist.run.exit_code == Some(0)
                && relist_departments
                    .is_some_and(|items| department_exists_in(items, &department_name))
            {
                department_exists = true;
                outputs.push(relist.output);
            } else {
                return command_failure(
                    ctx,
                    &record,
                    step,
                    &create_dept_raw,
                    "poph department create",
                    &[],
                );
            }
        } else {
            let parsed = parse_json_object(&create_dept_raw.run.stdout);
            let valid = parsed
                .as_ref()
                .is_some_and(|map| map.get("report_version").and_then(Value::as_u64) == Some(1));
            if !valid {
                return failure_with_output(
                    step,
                    "invalid_output",
                    "poph department create did not answer the expected JSON report",
                    &create_dept_raw.output,
                );
            }
            outputs.push(create_dept_raw.output);
        }
    }
    let skipped = org_exists && department_exists;
    let joined = if outputs.is_empty() {
        "organization already exists".to_string()
    } else {
        outputs.join("\n")
    };
    RawStepResult::Ok {
        skipped,
        output: truncate_text(
            &redact_for(ctx, Some(&record), &joined, &[]),
            MAX_OUTPUT_CHARS,
        ),
    }
}

async fn run_step_runner(ctx: &mut StepContext<'_>, step: ProvisionStepId) -> RawStepResult {
    match step {
        ProvisionStepId::Check => run_check(ctx).await,
        ProvisionStepId::Config => run_config(ctx).await,
        ProvisionStepId::Migrate => run_migrate(ctx).await,
        ProvisionStepId::Model => run_model(ctx).await,
        ProvisionStepId::Token => run_token(ctx).await,
        ProvisionStepId::Organization => run_organization(ctx).await,
    }
}

fn build_context(options: &ProvisionOptions) -> StepContext<'_> {
    let now = options
        .now
        .clone()
        .unwrap_or_else(|| Arc::new(|| format_iso_timestamp(now_epoch_ms())));
    let free_disk_bytes = options
        .free_disk_bytes
        .clone()
        .unwrap_or_else(|| Arc::new(|directory: &str| default_free_disk_bytes(directory)));
    let port_probe = options
        .port_probe
        .clone()
        .unwrap_or_else(|| Arc::new(StdPortProbe));
    let state = read_local_server_state(Path::new(&options.paths.state_path));
    StepContext {
        options,
        paths: &options.paths,
        platform: options.platform,
        parent_env: &options.parent_env,
        now,
        command_timeout_ms: options
            .command_timeout_ms
            .unwrap_or(DEFAULT_COMMAND_TIMEOUT_MS),
        model_timeout_ms: options.model_timeout_ms.unwrap_or(DEFAULT_MODEL_TIMEOUT_MS),
        min_free_disk_bytes: options
            .min_free_disk_bytes
            .unwrap_or(DEFAULT_MIN_FREE_DISK_BYTES),
        free_disk_bytes,
        port_probe,
        state,
    }
}

fn emit_progress(ctx: &StepContext<'_>, event: ProvisionProgress) {
    if let Some(handler) = &ctx.options.on_progress {
        handler(&event);
    }
}

fn persist_state(ctx: &StepContext<'_>) -> bool {
    write_local_server_state(Path::new(&ctx.paths.state_path), &ctx.state).is_ok()
}

async fn execute_step(ctx: &mut StepContext<'_>, step: ProvisionStepId) -> ProvisionStepOutcome {
    if ctx
        .options
        .signal
        .as_ref()
        .is_some_and(CancelToken::is_cancelled)
    {
        let error = step_error(step, "cancelled", "provisioning cancelled");
        ctx.state.last_error = None;
        ctx.state.updated_at = Some((ctx.now)());
        let _ = persist_state(ctx);
        emit_progress(
            ctx,
            ProvisionProgress {
                step,
                status: ProvisionProgressStatus::Failed,
                output: String::new(),
                error: Some(error.clone()),
            },
        );
        return ProvisionStepOutcome {
            step,
            ok: false,
            skipped: false,
            cancelled: true,
            output: String::new(),
            error: Some(error),
            state: ctx.state.clone(),
        };
    }
    emit_progress(
        ctx,
        ProvisionProgress {
            step,
            status: ProvisionProgressStatus::Started,
            output: String::new(),
            error: None,
        },
    );
    let raw = run_step_runner(ctx, step).await;
    match raw {
        RawStepResult::Ok { skipped, output } => {
            if !ctx.state.completed_steps.contains(&step) {
                let mut steps = ctx.state.completed_steps.clone();
                steps.push(step);
                ctx.state.completed_steps = canonical_steps(&steps);
            }
            ctx.state.last_error = None;
            ctx.state.updated_at = Some((ctx.now)());
            if !persist_state(ctx) {
                let error = step_error(
                    step,
                    "state_write_failed",
                    "could not persist provisioning state",
                );
                emit_progress(
                    ctx,
                    ProvisionProgress {
                        step,
                        status: ProvisionProgressStatus::Failed,
                        output: output.clone(),
                        error: Some(error.clone()),
                    },
                );
                return ProvisionStepOutcome {
                    step,
                    ok: false,
                    skipped: false,
                    cancelled: false,
                    output,
                    error: Some(error),
                    state: ctx.state.clone(),
                };
            }
            let status = if skipped {
                ProvisionProgressStatus::Skipped
            } else {
                ProvisionProgressStatus::Completed
            };
            emit_progress(
                ctx,
                ProvisionProgress {
                    step,
                    status,
                    output: output.clone(),
                    error: None,
                },
            );
            ProvisionStepOutcome {
                step,
                ok: true,
                skipped,
                cancelled: false,
                output,
                error: None,
                state: ctx.state.clone(),
            }
        }
        RawStepResult::Err {
            cancelled,
            error,
            output,
        } => {
            if cancelled {
                ctx.state.last_error = None;
            } else {
                ctx.state.last_error = Some(error.message.clone());
            }
            ctx.state.updated_at = Some((ctx.now)());
            let _ = persist_state(ctx);
            emit_progress(
                ctx,
                ProvisionProgress {
                    step,
                    status: ProvisionProgressStatus::Failed,
                    output: output.clone(),
                    error: Some(error.clone()),
                },
            );
            ProvisionStepOutcome {
                step,
                ok: false,
                skipped: false,
                cancelled,
                output,
                error: Some(error),
                state: ctx.state.clone(),
            }
        }
    }
}

fn is_satisfied(ctx: &mut StepContext<'_>, step: ProvisionStepId) -> bool {
    if !ctx.state.completed_steps.contains(&step) {
        return false;
    }
    let facts = read_config_facts_from_path(&ctx.paths.config_path);
    match step {
        ProvisionStepId::Check => ctx.state.port.is_some_and(is_allowed_port),
        ProvisionStepId::Config => {
            if !Path::new(&ctx.paths.config_path).exists()
                || !Path::new(&ctx.paths.secrets_path).exists()
            {
                return false;
            }
            let Some(facts_port) = facts.port else {
                return false;
            };
            if ctx.state.port.is_none() {
                ctx.state.port = Some(facts_port);
            }
            if Some(facts_port) != ctx.state.port {
                return false;
            }
            load_secrets(Path::new(&ctx.paths.secrets_path), &ctx.options.secrets).is_ok()
        }
        ProvisionStepId::Token => {
            if facts.token_hash.is_none() {
                return false;
            }
            match load_secrets(Path::new(&ctx.paths.secrets_path), &ctx.options.secrets) {
                Ok(loaded) => loaded.record.admin_token.is_some(),
                Err(_) => false,
            }
        }
        ProvisionStepId::Migrate | ProvisionStepId::Model | ProvisionStepId::Organization => true,
    }
}

fn secrets_status(ctx: &StepContext<'_>) -> (Option<SecretsBackend>, bool) {
    match load_secrets(Path::new(&ctx.paths.secrets_path), &ctx.options.secrets) {
        Ok(loaded) => (Some(loaded.backend), loaded.fallback_notice),
        Err(_) => (None, false),
    }
}

pub async fn run_provision_step(
    step: ProvisionStepId,
    options: &ProvisionOptions,
) -> ProvisionStepOutcome {
    let mut ctx = build_context(options);
    execute_step(&mut ctx, step).await
}

pub async fn provision_local_server(options: &ProvisionOptions) -> ProvisionResult {
    let mut ctx = build_context(options);
    let mut steps: Vec<ProvisionStepOutcome> = Vec::new();
    for step in PROVISION_STEP_IDS {
        if ctx
            .options
            .signal
            .as_ref()
            .is_some_and(CancelToken::is_cancelled)
        {
            let error = step_error(step, "cancelled", "provisioning cancelled");
            let (secrets_backend, fallback_notice) = secrets_status(&ctx);
            return ProvisionResult {
                ok: false,
                cancelled: true,
                failed_step: None,
                error: Some(error),
                steps,
                state: ctx.state.clone(),
                secrets_backend,
                fallback_notice,
            };
        }
        if is_satisfied(&mut ctx, step) {
            emit_progress(
                &ctx,
                ProvisionProgress {
                    step,
                    status: ProvisionProgressStatus::Skipped,
                    output: String::new(),
                    error: None,
                },
            );
            steps.push(ProvisionStepOutcome {
                step,
                ok: true,
                skipped: true,
                cancelled: false,
                output: String::new(),
                error: None,
                state: ctx.state.clone(),
            });
            continue;
        }
        let outcome = execute_step(&mut ctx, step).await;
        let failed = !outcome.ok;
        let cancelled = outcome.cancelled;
        let error = outcome.error.clone();
        steps.push(outcome);
        if failed {
            let (secrets_backend, fallback_notice) = secrets_status(&ctx);
            return ProvisionResult {
                ok: false,
                cancelled,
                failed_step: Some(step),
                error,
                steps,
                state: ctx.state.clone(),
                secrets_backend,
                fallback_notice,
            };
        }
    }
    let (secrets_backend, fallback_notice) = secrets_status(&ctx);
    ProvisionResult {
        ok: true,
        cancelled: false,
        failed_step: None,
        error: None,
        steps,
        state: ctx.state.clone(),
        secrets_backend,
        fallback_notice,
    }
}
