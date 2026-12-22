use crate::local::log_file::{
    DEFAULT_LOG_MAX_BYTES, DEFAULT_LOG_MAX_FILES, DEFAULT_RECENT_LOG_LINES, ServerLog,
    ServerLogOptions,
};
use crate::local::paths::{ServerPlatform, build_server_paths};
use crate::local::platform;
use crate::local::port::is_port_free;
use crate::local::state::{read_state_file_strict, write_local_server_state};
use crate::local::types::{
    LocalServerEnv, LocalServerState, LocalServerStatus, ProvisionStepId, format_iso_timestamp,
    now_epoch_ms,
};
use crate::probe::{HttpClient, HttpResponse, ReqwestClient};
use regex::Regex;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::watch;

pub const HEALTH_CHECK_TIMEOUT_MS: u64 = 25_000;

pub const HEALTH_POLL_INTERVAL_MS: u64 = 150;

pub const HEALTH_REQUEST_TIMEOUT_MS: u64 = 1_000;

pub const VERSION_CHECK_TIMEOUT_MS: u64 = 5_000;

pub const STOP_STDIN_TIMEOUT_MS: u64 = 10_000;

pub const STOP_KILL_TIMEOUT_MS: u64 = 2_000;

pub const STOP_QUIT_TIMEOUT_MS: u64 = 12_000;

pub const CRASH_BACKOFF_MS: [u64; 5] = [1_000, 2_000, 5_000, 10_000, 30_000];

pub const CRASH_WINDOW_MS: u64 = 5 * 60 * 1_000;

pub const MAX_CRASHES: usize = 5;

pub const RECENT_LOG_LINES: usize = DEFAULT_RECENT_LOG_LINES;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SupervisorErrorCode {
    PortInUse,
    HealthTimeout,
    CrashLoop,
    SpawnFailed,
    ServerExited,
}

impl SupervisorErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            SupervisorErrorCode::PortInUse => "port_in_use",
            SupervisorErrorCode::HealthTimeout => "health_timeout",
            SupervisorErrorCode::CrashLoop => "crash_loop",
            SupervisorErrorCode::SpawnFailed => "spawn_failed",
            SupervisorErrorCode::ServerExited => "server_exited",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SupervisorState {
    pub status: LocalServerStatus,
    pub port: u32,
    pub version: Option<String>,
    pub last_error: Option<String>,
    pub updated_at: Option<String>,
    pub completed_steps: Vec<ProvisionStepId>,
    pub error_code: Option<SupervisorErrorCode>,
    pub recent_log: Vec<String>,
}

impl SupervisorState {
    pub fn to_local_server_state(&self) -> LocalServerState {
        LocalServerState {
            status: self.status,
            port: Some(self.port),
            version: self.version.clone(),
            last_error: self.last_error.clone(),
            updated_at: self.updated_at.clone(),
            completed_steps: self.completed_steps.clone(),
        }
    }
}

pub type StateListener = Arc<dyn Fn(&SupervisorState) + Send + Sync>;

pub type EnvProvider = Arc<dyn Fn() -> Result<LocalServerEnv, String> + Send + Sync>;

pub type ClockFn = Arc<dyn Fn() -> u64 + Send + Sync>;

#[derive(Clone)]
pub struct SupervisorOptions {
    pub binary_path: String,
    pub config_path: String,
    pub server_dir: String,
    pub port: u16,
    pub env: EnvProvider,
    pub platform: ServerPlatform,
    pub http_client: Option<Arc<dyn HttpClient + Send + Sync>>,
    pub health_timeout_ms: u64,
    pub health_poll_ms: u64,
    pub health_request_timeout_ms: u64,
    pub version_timeout_ms: u64,
    pub stop_timeout_ms: u64,
    pub kill_timeout_ms: u64,
    pub quit_timeout_ms: u64,
    pub backoff_ms: Vec<u64>,
    pub crash_window_ms: u64,
    pub max_crashes: usize,
    pub recent_lines: usize,
    pub log_max_bytes: u64,
    pub log_max_files: usize,
    pub state_path: Option<String>,
    pub log_path: Option<String>,
    pub now: Option<ClockFn>,
    pub on_state_change: Option<StateListener>,
}

impl SupervisorOptions {
    pub fn new(
        binary_path: impl Into<String>,
        config_path: impl Into<String>,
        server_dir: impl Into<String>,
        port: u16,
        env: EnvProvider,
    ) -> Self {
        Self {
            binary_path: binary_path.into(),
            config_path: config_path.into(),
            server_dir: server_dir.into(),
            port,
            env,
            platform: ServerPlatform::current(),
            http_client: None,
            health_timeout_ms: HEALTH_CHECK_TIMEOUT_MS,
            health_poll_ms: HEALTH_POLL_INTERVAL_MS,
            health_request_timeout_ms: HEALTH_REQUEST_TIMEOUT_MS,
            version_timeout_ms: VERSION_CHECK_TIMEOUT_MS,
            stop_timeout_ms: STOP_STDIN_TIMEOUT_MS,
            kill_timeout_ms: STOP_KILL_TIMEOUT_MS,
            quit_timeout_ms: STOP_QUIT_TIMEOUT_MS,
            backoff_ms: CRASH_BACKOFF_MS.to_vec(),
            crash_window_ms: CRASH_WINDOW_MS,
            max_crashes: MAX_CRASHES,
            recent_lines: RECENT_LOG_LINES,
            log_max_bytes: DEFAULT_LOG_MAX_BYTES,
            log_max_files: DEFAULT_LOG_MAX_FILES,
            state_path: None,
            log_path: None,
            now: None,
            on_state_change: None,
        }
    }

    pub fn with_platform(mut self, platform: ServerPlatform) -> Self {
        self.platform = platform;
        self
    }

    pub fn with_http_client(mut self, client: Arc<dyn HttpClient + Send + Sync>) -> Self {
        self.http_client = Some(client);
        self
    }

    pub fn with_health_timeout_ms(mut self, value: u64) -> Self {
        self.health_timeout_ms = value;
        self
    }

    pub fn with_health_poll_ms(mut self, value: u64) -> Self {
        self.health_poll_ms = value;
        self
    }

    pub fn with_health_request_timeout_ms(mut self, value: u64) -> Self {
        self.health_request_timeout_ms = value;
        self
    }

    pub fn with_version_timeout_ms(mut self, value: u64) -> Self {
        self.version_timeout_ms = value;
        self
    }

    pub fn with_stop_timeout_ms(mut self, value: u64) -> Self {
        self.stop_timeout_ms = value;
        self
    }

    pub fn with_kill_timeout_ms(mut self, value: u64) -> Self {
        self.kill_timeout_ms = value;
        self
    }

    pub fn with_quit_timeout_ms(mut self, value: u64) -> Self {
        self.quit_timeout_ms = value;
        self
    }

    pub fn with_backoff_ms(mut self, values: Vec<u64>) -> Self {
        self.backoff_ms = values;
        self
    }

    pub fn with_crash_window_ms(mut self, value: u64) -> Self {
        self.crash_window_ms = value;
        self
    }

    pub fn with_max_crashes(mut self, value: usize) -> Self {
        self.max_crashes = value;
        self
    }

    pub fn with_recent_lines(mut self, value: usize) -> Self {
        self.recent_lines = value;
        self
    }

    pub fn with_log_max_bytes(mut self, value: u64) -> Self {
        self.log_max_bytes = value;
        self
    }

    pub fn with_log_max_files(mut self, value: usize) -> Self {
        self.log_max_files = value;
        self
    }

    pub fn with_state_path(mut self, path: impl Into<String>) -> Self {
        self.state_path = Some(path.into());
        self
    }

    pub fn with_log_path(mut self, path: impl Into<String>) -> Self {
        self.log_path = Some(path.into());
        self
    }

    pub fn with_now(mut self, now: ClockFn) -> Self {
        self.now = Some(now);
        self
    }

    pub fn with_on_state_change(mut self, listener: StateListener) -> Self {
        self.on_state_change = Some(listener);
        self
    }
}

struct ResolvedOptions {
    binary_path: String,
    config_path: String,
    server_dir: String,
    port: u16,
    env: EnvProvider,
    http_client: Arc<dyn HttpClient + Send + Sync>,
    health_timeout_ms: u64,
    health_poll_ms: u64,
    health_request_timeout_ms: u64,
    version_timeout_ms: u64,
    stop_timeout_ms: u64,
    kill_timeout_ms: u64,
    quit_timeout_ms: u64,
    backoff_ms: Vec<u64>,
    crash_window_ms: u64,
    max_crashes: usize,
    recent_lines: usize,
    state_path: PathBuf,
    now: ClockFn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AttemptOutcome {
    Running,
    Restarting,
    Failed,
    Stopped,
}

struct AttemptShared {
    token: u64,
    settled: AtomicBool,
    exited: AtomicBool,
    closing_for_failure: AtomicBool,
    abort_tx: watch::Sender<bool>,
    outcome_tx: watch::Sender<Option<AttemptOutcome>>,
    output_lines: Mutex<Vec<String>>,
}

#[derive(Debug, Clone, Copy, Default)]
struct ExitInfo {
    code: Option<i32>,
    signal: Option<i32>,
}

struct ChildHandle {
    id: u64,
    pid: u32,
    stdin: Mutex<Option<tokio::process::ChildStdin>>,
    exit_rx: watch::Receiver<Option<ExitInfo>>,
}

impl ChildHandle {
    fn exited(&self) -> bool {
        self.exit_rx.borrow().is_some()
    }
}

struct StateFields {
    status: LocalServerStatus,
    port: u32,
    version: Option<String>,
    last_error: Option<String>,
    error_code: Option<SupervisorErrorCode>,
    updated_at: Option<String>,
    completed_steps: Vec<ProvisionStepId>,
}

struct ListenerEntry {
    id: u64,
    listener: StateListener,
}

struct Inner {
    options: ResolvedOptions,
    state: Mutex<StateFields>,
    log: Mutex<ServerLog>,
    listeners: Mutex<Vec<ListenerEntry>>,
    token: AtomicU64,
    stop_requested: AtomicBool,
    version_checked: AtomicBool,
    child: Mutex<Option<ChildHandle>>,
    attempt: Mutex<Option<Arc<AttemptShared>>>,
    restart_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    crash_times: Mutex<Vec<u64>>,
    next_child_id: AtomicU64,
    next_listener_id: AtomicU64,
    launch_outcome: Mutex<Option<watch::Receiver<Option<AttemptOutcome>>>>,
}

#[derive(Clone)]
pub struct LocalServerSupervisor {
    inner: Arc<Inner>,
}

pub fn create_local_server_supervisor(options: SupervisorOptions) -> LocalServerSupervisor {
    LocalServerSupervisor::new(options)
}

static SECRET_ENV_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:key|token|secret|password|passwd|credential|authorization)")
        .expect("valid pattern")
});

pub fn secret_values_from_env(env: &LocalServerEnv) -> Vec<String> {
    let mut values: Vec<String> = Vec::new();
    for (name, value) in env {
        if SECRET_ENV_PATTERN.is_match(name) && value.len() >= 6 {
            values.push(value.clone());
        }
    }
    values
}

fn exit_info_from_status(status: std::process::ExitStatus) -> ExitInfo {
    #[cfg(unix)]
    let signal = {
        use std::os::unix::process::ExitStatusExt;
        status.signal()
    };
    #[cfg(not(unix))]
    let signal: Option<i32> = None;
    ExitInfo {
        code: status.code(),
        signal,
    }
}

fn describe_exit(info: ExitInfo) -> String {
    if let Some(signal) = info.signal {
        return format!("server exited with signal {}", signal_name(signal));
    }
    format!(
        "server exited with code {}",
        info.code
            .map(|code| code.to_string())
            .unwrap_or_else(|| "unknown".to_string())
    )
}

fn signal_name(signal: i32) -> String {
    match signal {
        1 => "SIGHUP".to_string(),
        2 => "SIGINT".to_string(),
        3 => "SIGQUIT".to_string(),
        6 => "SIGABRT".to_string(),
        9 => "SIGKILL".to_string(),
        15 => "SIGTERM".to_string(),
        other => other.to_string(),
    }
}

fn looks_like_port_in_use(text: &str) -> bool {
    let lowered = text.to_lowercase();
    lowered.contains("address already in use")
        || lowered.contains("eaddrinuse")
        || lowered.contains("only one usage of each socket address")
        || lowered.contains("port is already in use")
}

enum HealthOutcome {
    Healthy,
    Timeout,
    Aborted,
}

impl LocalServerSupervisor {
    pub fn new(options: SupervisorOptions) -> Self {
        let platform = options.platform;
        let paths = build_server_paths(&options.server_dir, platform);
        let state_path = options
            .state_path
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(&paths.state_path));
        let log_path = options
            .log_path
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(&paths.log_path));
        let now: ClockFn = options.now.unwrap_or_else(|| Arc::new(now_epoch_ms));
        let resolved = ResolvedOptions {
            binary_path: options.binary_path,
            config_path: options.config_path,
            server_dir: options.server_dir,
            port: options.port,
            env: options.env,
            http_client: options
                .http_client
                .unwrap_or_else(|| Arc::new(ReqwestClient::new())),
            health_timeout_ms: options.health_timeout_ms,
            health_poll_ms: options.health_poll_ms,
            health_request_timeout_ms: options.health_request_timeout_ms,
            version_timeout_ms: options.version_timeout_ms,
            stop_timeout_ms: options.stop_timeout_ms,
            kill_timeout_ms: options.kill_timeout_ms,
            quit_timeout_ms: options.quit_timeout_ms,
            backoff_ms: options.backoff_ms,
            crash_window_ms: options.crash_window_ms,
            max_crashes: options.max_crashes,
            recent_lines: options.recent_lines,
            state_path: state_path.clone(),
            now,
        };
        let log = ServerLog::new(
            ServerLogOptions::new(log_path)
                .with_max_bytes(options.log_max_bytes)
                .with_max_files(options.log_max_files)
                .with_recent_lines(options.recent_lines),
        );
        let mut fields = StateFields {
            status: LocalServerStatus::Stopped,
            port: options.port as u32,
            version: None,
            last_error: None,
            error_code: None,
            updated_at: None,
            completed_steps: Vec::new(),
        };
        if let Some(persisted) = read_state_file_strict(&state_path) {
            fields.version = persisted.version;
            fields.updated_at = persisted.updated_at;
            fields.completed_steps = persisted.completed_steps;
        }
        let inner = Arc::new(Inner {
            options: resolved,
            state: Mutex::new(fields),
            log: Mutex::new(log),
            listeners: Mutex::new(Vec::new()),
            token: AtomicU64::new(0),
            stop_requested: AtomicBool::new(false),
            version_checked: AtomicBool::new(false),
            child: Mutex::new(None),
            attempt: Mutex::new(None),
            restart_task: Mutex::new(None),
            crash_times: Mutex::new(Vec::new()),
            next_child_id: AtomicU64::new(0),
            next_listener_id: AtomicU64::new(0),
            launch_outcome: Mutex::new(None),
        });
        let supervisor = Self { inner };
        if let Some(listener) = options.on_state_change {
            supervisor.on_state_change(listener);
        }
        supervisor
    }

    pub fn get_state(&self) -> SupervisorState {
        let fields = self.inner.state.lock().expect("supervisor state lock");
        let recent_log = self
            .inner
            .log
            .lock()
            .expect("supervisor log lock")
            .recent_lines_limited(self.inner.options.recent_lines);
        SupervisorState {
            status: fields.status,
            port: fields.port,
            version: fields.version.clone(),
            last_error: fields.last_error.clone(),
            updated_at: fields.updated_at.clone(),
            completed_steps: fields.completed_steps.clone(),
            error_code: fields.error_code,
            recent_log,
        }
    }

    pub fn on_state_change(&self, listener: StateListener) -> u64 {
        let id = self.inner.next_listener_id.fetch_add(1, Ordering::SeqCst) + 1;
        self.inner
            .listeners
            .lock()
            .expect("supervisor listeners lock")
            .push(ListenerEntry { id, listener });
        id
    }

    pub fn remove_listener(&self, id: u64) {
        self.inner
            .listeners
            .lock()
            .expect("supervisor listeners lock")
            .retain(|entry| entry.id != id);
    }

    fn current_token(&self) -> u64 {
        self.inner.token.load(Ordering::SeqCst)
    }

    fn set_status(&self, status: LocalServerStatus) {
        let updated_at = format_iso_timestamp((self.inner.options.now)());
        {
            let mut fields = self.inner.state.lock().expect("supervisor state lock");
            fields.status = status;
            fields.updated_at = Some(updated_at);
        }
        self.persist_state();
        self.emit_state();
    }

    fn persist_state(&self) {
        let persisted = read_state_file_strict(&self.inner.options.state_path);
        let mut fields = self.inner.state.lock().expect("supervisor state lock");
        if let Some(persisted) = persisted {
            fields.completed_steps = persisted.completed_steps;
        }
        let payload = LocalServerState {
            status: fields.status,
            port: Some(fields.port),
            version: fields.version.clone(),
            last_error: fields.last_error.clone(),
            updated_at: fields.updated_at.clone(),
            completed_steps: fields.completed_steps.clone(),
        };
        let _ = write_local_server_state(&self.inner.options.state_path, &payload);
    }

    fn emit_state(&self) {
        let listeners: Vec<StateListener> = self
            .inner
            .listeners
            .lock()
            .expect("supervisor listeners lock")
            .iter()
            .map(|entry| entry.listener.clone())
            .collect();
        if listeners.is_empty() {
            return;
        }
        let snapshot = self.get_state();
        for listener in listeners {
            listener(&snapshot);
        }
    }

    fn settle_attempt(&self, attempt: &Arc<AttemptShared>, outcome: AttemptOutcome) {
        if attempt.settled.swap(true, Ordering::SeqCst) {
            return;
        }
        let _ = attempt.abort_tx.send(true);
        {
            let mut active = self.inner.attempt.lock().expect("supervisor attempt lock");
            if let Some(current) = active.as_ref()
                && Arc::ptr_eq(current, attempt)
            {
                *active = None;
            }
        }
        attempt.outcome_tx.send_replace(Some(outcome));
    }

    fn settle_active_attempt(&self, outcome: AttemptOutcome) {
        let active = self
            .inner
            .attempt
            .lock()
            .expect("supervisor attempt lock")
            .clone();
        if let Some(attempt) = active {
            self.settle_attempt(&attempt, outcome);
        }
    }

    fn fail_attempt(&self, attempt: &Arc<AttemptShared>, code: SupervisorErrorCode, message: &str) {
        if attempt.token != self.current_token() || self.inner.stop_requested.load(Ordering::SeqCst)
        {
            self.settle_attempt(attempt, AttemptOutcome::Stopped);
            return;
        }
        if attempt.settled.load(Ordering::SeqCst) {
            return;
        }
        {
            let mut fields = self.inner.state.lock().expect("supervisor state lock");
            fields.error_code = Some(code);
            fields.last_error = Some(message.to_string());
        }
        self.set_status(LocalServerStatus::Failed);
        self.settle_attempt(attempt, AttemptOutcome::Failed);
    }

    fn fail_running(&self, code: SupervisorErrorCode, message: &str) {
        {
            let mut fields = self.inner.state.lock().expect("supervisor state lock");
            fields.error_code = Some(code);
            fields.last_error = Some(message.to_string());
        }
        self.set_status(LocalServerStatus::Failed);
    }

    fn attempt_is_current(&self, attempt: &AttemptShared, abort: &watch::Receiver<bool>) -> bool {
        !attempt.settled.load(Ordering::SeqCst)
            && !*abort.borrow()
            && attempt.token == self.current_token()
            && !self.inner.stop_requested.load(Ordering::SeqCst)
    }

    pub async fn start(&self) -> SupervisorState {
        let status = self
            .inner
            .state
            .lock()
            .expect("supervisor state lock")
            .status;
        if status == LocalServerStatus::Restarting {
            self.shutdown(self.inner.options.quit_timeout_ms).await;
        }
        let (status, launch) = {
            let fields = self.inner.state.lock().expect("supervisor state lock");
            let launch = self
                .inner
                .launch_outcome
                .lock()
                .expect("supervisor launch lock")
                .clone();
            (fields.status, launch)
        };
        if status == LocalServerStatus::Running || status == LocalServerStatus::Starting {
            if status == LocalServerStatus::Starting
                && let Some(mut receiver) = launch
            {
                wait_outcome(&mut receiver).await;
            }
            return self.get_state();
        }
        self.cancel_restart();
        let token = self.inner.token.fetch_add(1, Ordering::SeqCst) + 1;
        self.inner.stop_requested.store(false, Ordering::SeqCst);
        self.inner
            .crash_times
            .lock()
            .expect("supervisor crash lock")
            .clear();
        self.inner.version_checked.store(false, Ordering::SeqCst);
        {
            let mut fields = self.inner.state.lock().expect("supervisor state lock");
            fields.error_code = None;
            fields.last_error = None;
            fields.port = self.inner.options.port as u32;
        }
        self.set_status(LocalServerStatus::Starting);
        self.launch(token, LocalServerStatus::Starting).await;
        self.get_state()
    }

    pub async fn stop(&self) -> SupervisorState {
        self.shutdown(self.inner.options.quit_timeout_ms).await
    }

    pub async fn stop_for_quit(&self) -> SupervisorState {
        self.shutdown(self.inner.options.quit_timeout_ms).await
    }

    pub async fn restart(&self) -> SupervisorState {
        self.stop().await;
        self.start().await
    }

    async fn launch(&self, token: u64, status: LocalServerStatus) -> AttemptOutcome {
        let (abort_tx, abort_rx) = watch::channel(false);
        let (outcome_tx, outcome_rx) = watch::channel(None);
        let attempt = Arc::new(AttemptShared {
            token,
            settled: AtomicBool::new(false),
            exited: AtomicBool::new(false),
            closing_for_failure: AtomicBool::new(false),
            abort_tx,
            outcome_tx,
            output_lines: Mutex::new(Vec::new()),
        });
        *self.inner.attempt.lock().expect("supervisor attempt lock") = Some(attempt.clone());
        *self
            .inner
            .launch_outcome
            .lock()
            .expect("supervisor launch lock") = Some(outcome_rx.clone());
        if self
            .inner
            .state
            .lock()
            .expect("supervisor state lock")
            .status
            != status
        {
            self.set_status(status);
        }
        self.run_attempt(attempt.clone(), abort_rx).await;
        if !attempt.settled.load(Ordering::SeqCst) {
            self.settle_attempt(&attempt, AttemptOutcome::Stopped);
        }
        let outcome = *outcome_rx.borrow();
        outcome.unwrap_or(AttemptOutcome::Stopped)
    }

    async fn run_attempt(&self, attempt: Arc<AttemptShared>, abort: watch::Receiver<bool>) {
        let env = match (self.inner.options.env)() {
            Ok(env) => env,
            Err(message) => {
                self.fail_attempt(&attempt, SupervisorErrorCode::SpawnFailed, &message);
                return;
            }
        };
        self.inner
            .log
            .lock()
            .expect("supervisor log lock")
            .set_secret_values(secret_values_from_env(&env));
        if !self.inner.version_checked.load(Ordering::SeqCst) {
            let version = self.run_version_check(&env, &abort).await;
            if !self.attempt_is_current(&attempt, &abort) {
                self.settle_attempt(&attempt, AttemptOutcome::Stopped);
                return;
            }
            self.inner.version_checked.store(true, Ordering::SeqCst);
            let changed = self
                .inner
                .state
                .lock()
                .expect("supervisor state lock")
                .version
                != version;
            if changed {
                {
                    let mut fields = self.inner.state.lock().expect("supervisor state lock");
                    fields.version = version;
                    fields.updated_at = Some(format_iso_timestamp((self.inner.options.now)()));
                    fields.port = self.inner.options.port as u32;
                }
                self.persist_state();
                self.emit_state();
            }
        }
        let port = self.inner.options.port;
        if !self.attempt_is_current(&attempt, &abort) {
            self.settle_attempt(&attempt, AttemptOutcome::Stopped);
            return;
        }
        if !is_port_free(port) {
            self.fail_attempt(
                &attempt,
                SupervisorErrorCode::PortInUse,
                &format!("port {port} is already in use"),
            );
            return;
        }
        if !self.attempt_is_current(&attempt, &abort) {
            self.settle_attempt(&attempt, AttemptOutcome::Stopped);
            return;
        }
        if let Err(error) = self.spawn_child(&env, &attempt) {
            self.fail_attempt(
                &attempt,
                SupervisorErrorCode::SpawnFailed,
                &format!("could not start the server binary: {error}"),
            );
            return;
        }
        let base_url = format!("http://127.0.0.1:{port}");
        let exit_rx = match &*self.inner.child.lock().expect("supervisor child lock") {
            Some(handle) => handle.exit_rx.clone(),
            None => watch::channel(None).1,
        };
        let outcome = self
            .wait_for_healthy(&attempt, &abort, exit_rx, &base_url)
            .await;
        if !self.attempt_is_current(&attempt, &abort) {
            self.settle_attempt(&attempt, AttemptOutcome::Stopped);
            return;
        }
        if attempt.exited.load(Ordering::SeqCst) {
            if !attempt.settled.load(Ordering::SeqCst) {
                self.handle_unexpected_exit(&attempt, "server exited during startup");
            }
            return;
        }
        match outcome {
            HealthOutcome::Healthy => {
                {
                    let mut fields = self.inner.state.lock().expect("supervisor state lock");
                    fields.error_code = None;
                    fields.last_error = None;
                }
                self.inner
                    .log
                    .lock()
                    .expect("supervisor log lock")
                    .set_secret_values(secret_values_from_env(&env));
                self.set_status(LocalServerStatus::Running);
                self.settle_attempt(&attempt, AttemptOutcome::Running);
            }
            HealthOutcome::Timeout => {
                attempt.closing_for_failure.store(true, Ordering::SeqCst);
                let handle = {
                    let mut slot = self.inner.child.lock().expect("supervisor child lock");
                    slot.take()
                };
                if let Some(handle) = handle {
                    let max_wait =
                        self.inner.options.stop_timeout_ms + self.inner.options.kill_timeout_ms;
                    self.terminate_child(&handle, max_wait).await;
                }
                if attempt.token != self.current_token()
                    || self.inner.stop_requested.load(Ordering::SeqCst)
                {
                    self.settle_attempt(&attempt, AttemptOutcome::Stopped);
                    return;
                }
                self.fail_attempt(
                    &attempt,
                    SupervisorErrorCode::HealthTimeout,
                    &format!(
                        "the server did not become healthy within {} ms",
                        self.inner.options.health_timeout_ms
                    ),
                );
            }
            HealthOutcome::Aborted => {
                self.settle_attempt(&attempt, AttemptOutcome::Stopped);
            }
        }
    }

    fn record_line(&self, attempt: &AttemptShared, raw_line: &str) {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.is_empty() {
            return;
        }
        self.inner
            .log
            .lock()
            .expect("supervisor log lock")
            .append_line(line);
        let mut lines = attempt.output_lines.lock().expect("supervisor output lock");
        lines.push(line.to_string());
        if lines.len() > 200 {
            let overflow = lines.len() - 200;
            lines.drain(0..overflow);
        }
    }

    fn spawn_child(
        &self,
        env: &LocalServerEnv,
        attempt: &Arc<AttemptShared>,
    ) -> Result<(), String> {
        let mut command = Command::new(&self.inner.options.binary_path);
        command
            .args([
                "--config".to_string(),
                self.inner.options.config_path.clone(),
                "serve".to_string(),
                "--stop-on-stdin-eof".to_string(),
            ])
            .current_dir(&self.inner.options.server_dir)
            .env_clear()
            .envs(env)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(false);
        platform::hide_console(&mut command);
        let mut child = command.spawn().map_err(|error| error.to_string())?;
        let pid = child.id().unwrap_or(0);
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let child_id = self.inner.next_child_id.fetch_add(1, Ordering::SeqCst) + 1;
        let (exit_tx, exit_rx) = watch::channel::<Option<ExitInfo>>(None);
        let stdout_task = stdout
            .map(|reader| tokio::spawn(read_child_lines(reader, self.clone(), attempt.clone())));
        let stderr_task = stderr
            .map(|reader| tokio::spawn(read_child_lines(reader, self.clone(), attempt.clone())));
        let wait_tx = exit_tx.clone();
        tokio::spawn(async move {
            let info = match child.wait().await {
                Ok(status) => exit_info_from_status(status),
                Err(_) => ExitInfo::default(),
            };
            if let Some(task) = stdout_task {
                let _ = task.await;
            }
            if let Some(task) = stderr_task {
                let _ = task.await;
            }
            let _ = wait_tx.send(Some(info));
        });
        let handle = ChildHandle {
            id: child_id,
            pid,
            stdin: Mutex::new(stdin),
            exit_rx: exit_rx.clone(),
        };
        *self.inner.child.lock().expect("supervisor child lock") = Some(handle);
        let supervisor = self.clone();
        let watcher_attempt = attempt.clone();
        let mut watcher_rx = exit_rx;
        tokio::spawn(async move {
            wait_exit_signal(&mut watcher_rx).await;
            let info = (*watcher_rx.borrow()).unwrap_or_default();
            supervisor.handle_child_close(watcher_attempt, child_id, info);
        });
        Ok(())
    }

    fn handle_child_close(&self, attempt: Arc<AttemptShared>, child_id: u64, info: ExitInfo) {
        {
            let mut slot = self.inner.child.lock().expect("supervisor child lock");
            if slot.as_ref().is_some_and(|handle| handle.id == child_id) {
                slot.take();
            }
        }
        if attempt.token != self.current_token()
            || self.inner.stop_requested.load(Ordering::SeqCst)
            || attempt.closing_for_failure.load(Ordering::SeqCst)
        {
            return;
        }
        attempt.exited.store(true, Ordering::SeqCst);
        let description = describe_exit(info);
        if !attempt.settled.load(Ordering::SeqCst) {
            if self.output_looks_like_port_in_use(&attempt) {
                let port = self.inner.options.port;
                self.fail_attempt(
                    &attempt,
                    SupervisorErrorCode::PortInUse,
                    &format!("port {port} is already in use"),
                );
                return;
            }
            self.handle_unexpected_exit(&attempt, &description);
            return;
        }
        if self
            .inner
            .state
            .lock()
            .expect("supervisor state lock")
            .status
            == LocalServerStatus::Running
        {
            self.handle_crash(&description);
        }
    }

    fn output_looks_like_port_in_use(&self, attempt: &AttemptShared) -> bool {
        let lines = attempt.output_lines.lock().expect("supervisor output lock");
        looks_like_port_in_use(&lines.join("\n"))
    }

    fn handle_unexpected_exit(&self, attempt: &Arc<AttemptShared>, description: &str) {
        if attempt.token != self.current_token() || self.inner.stop_requested.load(Ordering::SeqCst)
        {
            self.settle_attempt(attempt, AttemptOutcome::Stopped);
            return;
        }
        if self.output_looks_like_port_in_use(attempt) {
            let port = self.inner.options.port;
            self.fail_attempt(
                attempt,
                SupervisorErrorCode::PortInUse,
                &format!("port {port} is already in use"),
            );
            return;
        }
        self.handle_crash(description);
        if !attempt.settled.load(Ordering::SeqCst) {
            self.settle_attempt(attempt, AttemptOutcome::Failed);
        }
    }

    fn handle_crash(&self, description: &str) {
        if self.inner.stop_requested.load(Ordering::SeqCst) {
            return;
        }
        let current = (self.inner.options.now)();
        let count = {
            let mut crash_times = self
                .inner
                .crash_times
                .lock()
                .expect("supervisor crash lock");
            crash_times.retain(|timestamp| {
                current.saturating_sub(*timestamp) <= self.inner.options.crash_window_ms
            });
            crash_times.push(current);
            crash_times.len()
        };
        if count >= self.inner.options.max_crashes {
            self.fail_running(
                SupervisorErrorCode::CrashLoop,
                &format!(
                    "server crashed {count} times within {} ms: {description}",
                    self.inner.options.crash_window_ms
                ),
            );
            self.settle_active_attempt(AttemptOutcome::Failed);
            return;
        }
        let backoff = if self.inner.options.backoff_ms.is_empty() {
            0
        } else {
            let index = (count - 1).min(self.inner.options.backoff_ms.len() - 1);
            self.inner.options.backoff_ms[index]
        };
        {
            let mut fields = self.inner.state.lock().expect("supervisor state lock");
            fields.error_code = None;
            fields.last_error = Some(description.to_string());
        }
        self.set_status(LocalServerStatus::Restarting);
        self.settle_active_attempt(AttemptOutcome::Restarting);
        self.schedule_restart(self.current_token(), backoff);
    }

    fn schedule_restart(&self, token: u64, backoff_ms: u64) {
        self.cancel_restart();
        let supervisor = self.clone();
        let handle = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
            if token != supervisor.current_token()
                || supervisor.inner.stop_requested.load(Ordering::SeqCst)
            {
                return;
            }
            supervisor
                .launch(token, LocalServerStatus::Restarting)
                .await;
        });
        *self
            .inner
            .restart_task
            .lock()
            .expect("supervisor restart lock") = Some(handle);
    }

    fn cancel_restart(&self) {
        let handle = self
            .inner
            .restart_task
            .lock()
            .expect("supervisor restart lock")
            .take();
        if let Some(handle) = handle {
            handle.abort();
        }
    }

    async fn wait_for_healthy(
        &self,
        attempt: &Arc<AttemptShared>,
        abort: &watch::Receiver<bool>,
        exit_rx: watch::Receiver<Option<ExitInfo>>,
        base_url: &str,
    ) -> HealthOutcome {
        let deadline = (self.inner.options.now)() + self.inner.options.health_timeout_ms;
        loop {
            if attempt.settled.load(Ordering::SeqCst)
                || attempt.exited.load(Ordering::SeqCst)
                || *abort.borrow()
                || self.inner.stop_requested.load(Ordering::SeqCst)
                || attempt.token != self.current_token()
            {
                return HealthOutcome::Aborted;
            }
            let remaining = deadline.saturating_sub((self.inner.options.now)());
            if remaining == 0 {
                break;
            }
            let request_timeout = self
                .inner
                .options
                .health_request_timeout_ms
                .min(remaining)
                .max(1);
            let healthy = self.probe_healthy(base_url, request_timeout).await;
            if attempt.settled.load(Ordering::SeqCst)
                || attempt.exited.load(Ordering::SeqCst)
                || *abort.borrow()
                || self.inner.stop_requested.load(Ordering::SeqCst)
                || attempt.token != self.current_token()
            {
                return HealthOutcome::Aborted;
            }
            if healthy {
                return HealthOutcome::Healthy;
            }
            let wait_remaining = deadline.saturating_sub((self.inner.options.now)());
            if wait_remaining == 0 {
                break;
            }
            let wait_ms = self.inner.options.health_poll_ms.min(wait_remaining);
            let mut abort_rx = abort.clone();
            let mut exit_watch = exit_rx.clone();
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(wait_ms)) => {}
                _ = wait_abort(&mut abort_rx) => {
                    return HealthOutcome::Aborted;
                }
                _ = wait_exit_signal(&mut exit_watch) => {
                    return HealthOutcome::Aborted;
                }
            }
        }
        if attempt.settled.load(Ordering::SeqCst)
            || attempt.exited.load(Ordering::SeqCst)
            || *abort.borrow()
            || self.inner.stop_requested.load(Ordering::SeqCst)
            || attempt.token != self.current_token()
        {
            HealthOutcome::Aborted
        } else {
            HealthOutcome::Timeout
        }
    }

    async fn request_text(&self, url: String, timeout_ms: u64) -> Option<HttpResponse> {
        let client = self.inner.options.http_client.clone();
        let timeout = Duration::from_millis(timeout_ms.max(1));
        tokio::task::spawn_blocking(move || client.get(&url, timeout).ok())
            .await
            .ok()
            .flatten()
    }

    async fn probe_healthy(&self, base_url: &str, timeout_ms: u64) -> bool {
        let health = self
            .request_text(format!("{base_url}/healthz"), timeout_ms)
            .await;
        if health.is_none_or(|response| response.status != 200) {
            return false;
        }
        let config = self
            .request_text(format!("{base_url}/admin/v1/ui-config"), timeout_ms)
            .await;
        let Some(config) = config else {
            return false;
        };
        if config.status != 200 {
            return false;
        }
        match serde_json::from_str::<serde_json::Value>(&config.body) {
            Ok(serde_json::Value::Object(record)) => record
                .get("product_name")
                .is_some_and(|value| value.is_string()),
            _ => false,
        }
    }

    async fn run_version_check(
        &self,
        env: &LocalServerEnv,
        abort: &watch::Receiver<bool>,
    ) -> Option<String> {
        let mut command = Command::new(&self.inner.options.binary_path);
        command
            .args(["--version".to_string()])
            .env_clear()
            .envs(env)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(false);
        platform::hide_console(&mut command);
        let mut child = command.spawn().ok()?;
        let pid = child.id();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let stdout_task = tokio::spawn(read_all(stdout));
        let stderr_task = tokio::spawn(read_all(stderr));
        let (status_tx, mut status_rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let status = child.wait().await;
            let _ = status_tx.send(status);
        });
        let timeout_ms = self.inner.options.version_timeout_ms;
        let mut abort_rx = abort.clone();
        let status = {
            let timeout_future = tokio::time::sleep(Duration::from_millis(timeout_ms));
            tokio::pin!(timeout_future);
            tokio::select! {
                result = &mut status_rx => result.ok(),
                _ = &mut timeout_future => {
                    send_kill(pid);
                    status_rx.await.ok()
                }
                _ = wait_abort(&mut abort_rx) => {
                    send_kill(pid);
                    status_rx.await.ok()
                }
            }
        };
        let stdout = stdout_task.await.unwrap_or_default();
        let stderr = stderr_task.await.unwrap_or_default();
        let status = status?.ok()?;
        if status.code() != Some(0) {
            return None;
        }
        let output = if stdout.trim().is_empty() {
            stderr
        } else {
            stdout
        };
        output
            .lines()
            .map(|line| line.trim())
            .find(|line| !line.is_empty())
            .map(|line| line.to_string())
    }

    async fn terminate_child(&self, handle: &ChildHandle, max_wait_ms: u64) {
        if handle.exited() {
            return;
        }
        let started = Instant::now();
        let deadline = started + Duration::from_millis(max_wait_ms);
        drop(handle.stdin.lock().expect("supervisor stdin lock").take());
        let graceful_end =
            (started + Duration::from_millis(self.inner.options.stop_timeout_ms)).min(deadline);
        if self.wait_for_exit(handle, graceful_end).await {
            return;
        }
        send_int(handle.pid);
        let kill_end = (Instant::now() + Duration::from_millis(self.inner.options.kill_timeout_ms))
            .min(deadline);
        if self.wait_for_exit(handle, kill_end).await {
            return;
        }
        send_kill(Some(handle.pid));
        let final_end = deadline.min(Instant::now() + Duration::from_millis(250));
        self.wait_for_exit(handle, final_end).await;
    }

    async fn wait_for_exit(&self, handle: &ChildHandle, end: Instant) -> bool {
        if handle.exited() {
            return true;
        }
        let remaining = end.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return false;
        }
        let mut rx = handle.exit_rx.clone();
        tokio::select! {
            _ = wait_exit_signal(&mut rx) => true,
            _ = tokio::time::sleep(remaining) => handle.exited(),
        }
    }

    async fn shutdown(&self, max_wait_ms: u64) -> SupervisorState {
        let token = self.inner.token.fetch_add(1, Ordering::SeqCst) + 1;
        self.inner.stop_requested.store(true, Ordering::SeqCst);
        self.cancel_restart();
        let active = self
            .inner
            .attempt
            .lock()
            .expect("supervisor attempt lock")
            .clone();
        if let Some(attempt) = active {
            self.settle_attempt(&attempt, AttemptOutcome::Stopped);
        }
        let handle = self
            .inner
            .child
            .lock()
            .expect("supervisor child lock")
            .take();
        if let Some(handle) = handle {
            self.terminate_child(&handle, max_wait_ms).await;
        }
        let active = self
            .inner
            .attempt
            .lock()
            .expect("supervisor attempt lock")
            .clone();
        if let Some(attempt) = active {
            self.settle_attempt(&attempt, AttemptOutcome::Stopped);
        }
        if token == self.current_token() {
            {
                let mut fields = self.inner.state.lock().expect("supervisor state lock");
                fields.error_code = None;
                fields.last_error = None;
            }
            self.set_status(LocalServerStatus::Stopped);
        }
        self.get_state()
    }
}

async fn wait_abort(receiver: &mut watch::Receiver<bool>) {
    let _ = receiver.wait_for(|value| *value).await;
}

async fn wait_exit_signal(receiver: &mut watch::Receiver<Option<ExitInfo>>) {
    let _ = receiver.wait_for(|value| value.is_some()).await;
}

async fn wait_outcome(receiver: &mut watch::Receiver<Option<AttemptOutcome>>) {
    let _ = receiver.wait_for(|value| value.is_some()).await;
}

async fn read_all<R: AsyncRead + Unpin>(reader: Option<R>) -> String {
    let Some(mut reader) = reader else {
        return String::new();
    };
    let mut buffer: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) => break,
            Ok(count) => buffer.extend_from_slice(&chunk[..count]),
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&buffer).into_owned()
}

async fn read_child_lines<R: AsyncRead + Unpin + Send + 'static>(
    reader: R,
    supervisor: LocalServerSupervisor,
    attempt: Arc<AttemptShared>,
) {
    let mut reader = BufReader::new(reader);
    let mut buffer: Vec<u8> = Vec::new();
    loop {
        buffer.clear();
        match reader.read_until(b'\n', &mut buffer).await {
            Ok(0) => break,
            Ok(_) => {
                let line = if buffer.ends_with(b"\n") {
                    &buffer[..buffer.len() - 1]
                } else {
                    &buffer[..]
                };
                supervisor.record_line(&attempt, &String::from_utf8_lossy(line));
            }
            Err(_) => break,
        }
    }
}

#[cfg(unix)]
fn send_signal(pid: Option<u32>, signal: rustix::process::Signal) {
    if let Some(pid) = pid
        && let Some(pid) = rustix::process::Pid::from_raw(pid as i32)
    {
        let _ = rustix::process::kill_process(pid, signal);
    }
}

#[cfg(unix)]
fn send_int(pid: u32) {
    send_signal(Some(pid), rustix::process::Signal::INT);
}

#[cfg(windows)]
fn send_int(pid: u32) {
    platform::kill_process_tree(pid);
}

#[cfg(not(any(unix, windows)))]
fn send_int(_pid: u32) {}

#[cfg(unix)]
fn send_kill(pid: Option<u32>) {
    send_signal(pid, rustix::process::Signal::KILL);
}

#[cfg(windows)]
fn send_kill(pid: Option<u32>) {
    if let Some(pid) = pid {
        platform::kill_process_tree(pid);
    }
}

#[cfg(not(any(unix, windows)))]
fn send_kill(_pid: Option<u32>) {}
