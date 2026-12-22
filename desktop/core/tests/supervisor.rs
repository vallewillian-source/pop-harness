use poph_desktop_tauri_core::local::config_file::{PophTomlInput, render_poph_toml};
use poph_desktop_tauri_core::local::paths::ServerPlatform;
use poph_desktop_tauri_core::local::supervisor::{
    CRASH_BACKOFF_MS, CRASH_WINDOW_MS, HEALTH_CHECK_TIMEOUT_MS, LocalServerSupervisor, MAX_CRASHES,
    STOP_KILL_TIMEOUT_MS, STOP_QUIT_TIMEOUT_MS, STOP_STDIN_TIMEOUT_MS, StateListener,
    SupervisorErrorCode, SupervisorOptions, SupervisorState, create_local_server_supervisor,
};
use poph_desktop_tauri_core::local::types::{LocalServerEnv, LocalServerStatus, ProvisionStepId};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LLM_SECRET: &str = "llm-secret-value-abcdef123456";
const SHARED_SECRET: &str = "exact-shared-secret-value-123";
const BEARER_TOKEN: &str = "fake-token-abcdef0123456789";
const API_KEY: &str = "fake-api-key-112233445566";

fn fake_serve() -> String {
    env!("CARGO_BIN_EXE_fake-serve").to_string()
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_root(label: &str) -> PathBuf {
    let serial = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!(
        "poph-tauri-sup-{}-{}-{}",
        label,
        std::process::id(),
        serial
    ));
    fs::create_dir_all(&path).expect("temp root");
    path
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
}

fn free_port() -> u16 {
    static ISSUED: Mutex<Option<HashSet<u16>>> = Mutex::new(None);
    loop {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
        let port = listener.local_addr().expect("addr").port();
        drop(listener);
        let mut guard = ISSUED.lock().expect("issued ports");
        let issued = guard.get_or_insert_with(HashSet::new);
        if issued.insert(port) {
            return port;
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
struct TraceEvent {
    at: u64,
    pid: u32,
    event: String,
    #[serde(default)]
    args: Option<Vec<String>>,
}

#[derive(Default)]
struct SupervisorOverrides {
    health_timeout_ms: Option<u64>,
    health_poll_ms: Option<u64>,
    health_request_timeout_ms: Option<u64>,
    version_timeout_ms: Option<u64>,
    stop_timeout_ms: Option<u64>,
    kill_timeout_ms: Option<u64>,
    quit_timeout_ms: Option<u64>,
    backoff_ms: Option<Vec<u64>>,
    crash_window_ms: Option<u64>,
    max_crashes: Option<usize>,
    recent_lines: Option<usize>,
    log_max_bytes: Option<u64>,
    log_max_files: Option<usize>,
    on_state_change: Option<StateListener>,
}

#[derive(Default)]
struct SetupOptions {
    port: Option<u16>,
    env: Vec<(String, String)>,
    completed_steps: Option<Vec<ProvisionStepId>>,
    supervisor: SupervisorOverrides,
}

struct FakeSetup {
    root: PathBuf,
    server_dir: PathBuf,
    config_path: PathBuf,
    trace_path: PathBuf,
    state_path: PathBuf,
    log_path: PathBuf,
    port: u16,
    supervisor: LocalServerSupervisor,
    env_calls: Arc<AtomicUsize>,
}

impl Drop for FakeSetup {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("fake setup port: {}", self.port);
            eprintln!(
                "fake setup trace:\n{}",
                fs::read_to_string(&self.trace_path).unwrap_or_default()
            );
            eprintln!(
                "fake setup state:\n{}",
                fs::read_to_string(&self.state_path).unwrap_or_default()
            );
            eprintln!(
                "fake setup log:\n{}",
                fs::read_to_string(&self.log_path).unwrap_or_default()
            );
            eprintln!("fake setup supervisor: {:?}", self.supervisor.get_state());
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl FakeSetup {
    fn trace(&self) -> Vec<TraceEvent> {
        let Ok(text) = fs::read_to_string(&self.trace_path) else {
            return Vec::new();
        };
        text.lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str::<TraceEvent>(line).expect("trace json"))
            .collect()
    }

    fn state_file(&self) -> Value {
        let text = fs::read_to_string(&self.state_path).expect("state file");
        serde_json::from_str(&text).expect("state json")
    }
}

fn setup_fake(options: SetupOptions) -> FakeSetup {
    let root = temp_root("setup");
    let server_dir = root.join("server");
    fs::create_dir_all(&server_dir).expect("server dir");
    let port = options.port.unwrap_or_else(free_port);
    let config_path = server_dir.join("poph.toml");
    let config = render_poph_toml(&PophTomlInput {
        address: None,
        port,
        data_directory: server_dir.join("data").to_string_lossy().into_owned(),
        default_locale: "en-US".to_string(),
        llm: None,
        global_token_hash: None,
        global_token_label: None,
    });
    fs::write(&config_path, config).expect("config");
    let trace_path = root.join("trace.jsonl");
    let state_path = server_dir.join("state.json");
    let log_path = server_dir.join("logs").join("poph.log");
    if let Some(steps) = &options.completed_steps {
        let state = json!({
            "status": "stopped",
            "port": null,
            "version": null,
            "lastError": null,
            "updatedAt": null,
            "completedSteps": steps,
        });
        fs::write(
            &state_path,
            format!("{}\n", serde_json::to_string_pretty(&state).expect("state")),
        )
        .expect("seed state");
    }
    let mut env: LocalServerEnv = BTreeMap::new();
    env.insert(
        "PATH".to_string(),
        std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string()),
    );
    env.insert(
        "HOME".to_string(),
        root.join("home").to_string_lossy().into_owned(),
    );
    env.insert(
        "FAKE_SERVE_TRACE".to_string(),
        trace_path.to_string_lossy().into_owned(),
    );
    env.insert("FAKE_SERVE_PORT".to_string(), port.to_string());
    env.insert("FAKE_SERVE_SECRET".to_string(), SHARED_SECRET.to_string());
    env.insert("POPH_DESKTOP_LLM_KEY".to_string(), LLM_SECRET.to_string());
    for (name, value) in options.env {
        env.insert(name, value);
    }
    let env_calls = Arc::new(AtomicUsize::new(0));
    let calls = env_calls.clone();
    let env_snapshot = env.clone();
    let env_provider: poph_desktop_tauri_core::local::supervisor::EnvProvider =
        Arc::new(move || {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(env_snapshot.clone())
        });
    let overrides = options.supervisor;
    let mut supervisor_options = SupervisorOptions::new(
        fake_serve(),
        config_path.to_string_lossy().into_owned(),
        server_dir.to_string_lossy().into_owned(),
        port,
        env_provider,
    )
    .with_platform(ServerPlatform::Linux)
    .with_health_timeout_ms(3000)
    .with_health_poll_ms(5)
    .with_health_request_timeout_ms(200)
    .with_version_timeout_ms(2000)
    .with_stop_timeout_ms(150)
    .with_kill_timeout_ms(100)
    .with_quit_timeout_ms(400)
    .with_backoff_ms(vec![40, 60, 80, 100, 120])
    .with_crash_window_ms(5000);
    if let Some(value) = overrides.health_timeout_ms {
        supervisor_options = supervisor_options.with_health_timeout_ms(value);
    }
    if let Some(value) = overrides.health_poll_ms {
        supervisor_options = supervisor_options.with_health_poll_ms(value);
    }
    if let Some(value) = overrides.health_request_timeout_ms {
        supervisor_options = supervisor_options.with_health_request_timeout_ms(value);
    }
    if let Some(value) = overrides.version_timeout_ms {
        supervisor_options = supervisor_options.with_version_timeout_ms(value);
    }
    if let Some(value) = overrides.stop_timeout_ms {
        supervisor_options = supervisor_options.with_stop_timeout_ms(value);
    }
    if let Some(value) = overrides.kill_timeout_ms {
        supervisor_options = supervisor_options.with_kill_timeout_ms(value);
    }
    if let Some(value) = overrides.quit_timeout_ms {
        supervisor_options = supervisor_options.with_quit_timeout_ms(value);
    }
    if let Some(value) = overrides.backoff_ms {
        supervisor_options = supervisor_options.with_backoff_ms(value);
    }
    if let Some(value) = overrides.crash_window_ms {
        supervisor_options = supervisor_options.with_crash_window_ms(value);
    }
    if let Some(value) = overrides.max_crashes {
        supervisor_options = supervisor_options.with_max_crashes(value);
    }
    if let Some(value) = overrides.recent_lines {
        supervisor_options = supervisor_options.with_recent_lines(value);
    }
    if let Some(value) = overrides.log_max_bytes {
        supervisor_options = supervisor_options.with_log_max_bytes(value);
    }
    if let Some(value) = overrides.log_max_files {
        supervisor_options = supervisor_options.with_log_max_files(value);
    }
    if let Some(listener) = overrides.on_state_change {
        supervisor_options = supervisor_options.with_on_state_change(listener);
    }
    let supervisor = LocalServerSupervisor::new(supervisor_options);
    FakeSetup {
        root,
        server_dir,
        config_path,
        trace_path,
        state_path,
        log_path,
        port,
        supervisor,
        env_calls,
    }
}

fn pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Path::new(&format!("/proc/{pid}")).exists()
    }
    #[cfg(target_os = "macos")]
    {
        let Ok(output) = std::process::Command::new("ps")
            .args(["-p", &pid.to_string(), "-o", "pid="])
            .output()
        else {
            return false;
        };
        output.status.success() && !output.stdout.is_empty()
    }
    #[cfg(windows)]
    {
        let filter = format!("PID eq {pid}");
        let Ok(output) = std::process::Command::new("tasklist")
            .args(["/FI", &filter, "/NH", "/FO", "CSV"])
            .output()
        else {
            return false;
        };
        let text = String::from_utf8_lossy(&output.stdout);
        text.contains(&format!("\"{pid}\""))
    }
    #[cfg(not(any(unix, windows)))]
    {
        false
    }
}

async fn wait_for_pid_dead(pid: u32, timeout_ms: u64) {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    while Instant::now() < deadline {
        if !pid_alive(pid) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("pid {pid} still alive after {timeout_ms} ms");
}

async fn wait_for<T, F>(timeout_ms: u64, mut predicate: F) -> T
where
    F: FnMut() -> Option<T>,
{
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    while Instant::now() < deadline {
        if let Some(value) = predicate() {
            return value;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("condition not met within {timeout_ms} ms");
}

#[test]
fn exposes_documented_lifecycle_constants() {
    assert_eq!(HEALTH_CHECK_TIMEOUT_MS, 25_000);
    assert_eq!(CRASH_BACKOFF_MS, [1_000, 2_000, 5_000, 10_000, 30_000]);
    assert_eq!(CRASH_WINDOW_MS, 5 * 60 * 1_000);
    assert_eq!(MAX_CRASHES, 5);
    assert_eq!(STOP_STDIN_TIMEOUT_MS, 10_000);
    assert_eq!(STOP_KILL_TIMEOUT_MS, 2_000);
    assert_eq!(STOP_QUIT_TIMEOUT_MS, 12_000);
}

#[test]
fn starts_healthy_records_version_args_redacts_output_and_stops_on_stdin_eof() {
    let states: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let collected = states.clone();
    let listener: Arc<dyn Fn(&SupervisorState) + Send + Sync> = Arc::new(move |state| {
        collected
            .lock()
            .expect("states")
            .push(state.status.as_str().to_string());
    });
    let fake = setup_fake(SetupOptions {
        completed_steps: Some(vec![ProvisionStepId::Config, ProvisionStepId::Migrate]),
        supervisor: SupervisorOverrides {
            on_state_change: Some(listener),
            ..SupervisorOverrides::default()
        },
        ..SetupOptions::default()
    });
    let rt = runtime();
    rt.block_on(async {
        let started = fake.supervisor.start().await;
        assert_eq!(started.status, LocalServerStatus::Running);
        assert_eq!(started.port, u32::from(fake.port));
        assert_eq!(started.version.as_deref(), Some("poph 9.9.9"));
        assert_eq!(started.error_code, None);
        assert_eq!(started.last_error, None);
        assert_eq!(
            started.completed_steps,
            vec![ProvisionStepId::Config, ProvisionStepId::Migrate]
        );
        assert_eq!(fake.env_calls.load(Ordering::SeqCst), 1);
        let observed = states.lock().expect("states").clone();
        assert!(observed.contains(&"starting".to_string()));
        assert!(observed.contains(&"running".to_string()));
        let trace = fake.trace();
        let start_event = trace
            .iter()
            .find(|event| event.event == "start")
            .expect("start event");
        assert_eq!(
            start_event.args.clone().unwrap_or_default(),
            vec![
                "--config".to_string(),
                fake.config_path.to_string_lossy().into_owned(),
                "serve".to_string(),
                "--stop-on-stdin-eof".to_string(),
            ]
        );
        assert!(trace.iter().any(|event| event.event == "health-request"));
        assert!(trace.iter().any(|event| event.event == "ui-config-request"));
        let listen_event = trace
            .iter()
            .find(|event| event.event == "listen")
            .expect("listen event");
        assert!(listen_event.pid > 0);
        let persisted = fake.state_file();
        assert_eq!(persisted["status"], json!("running"));
        assert_eq!(persisted["port"], json!(fake.port));
        assert_eq!(persisted["version"], json!("poph 9.9.9"));
        assert!(persisted["lastError"].is_null());
        assert_eq!(persisted["completedSteps"], json!(["config", "migrate"]));
        assert!(persisted["updatedAt"].is_string());
        let log_content = fs::read_to_string(&fake.log_path).expect("log content");
        assert!(log_content.contains("listening on"));
        assert!(log_content.contains("[redacted]"));
        for secret in [LLM_SECRET, SHARED_SECRET, BEARER_TOKEN, API_KEY] {
            assert!(!log_content.contains(secret));
        }
        let recent = started.recent_log.join("\n");
        assert!(!recent.contains(LLM_SECRET));
        assert!(!recent.contains(SHARED_SECRET));
        let stopped = fake.supervisor.stop().await;
        assert_eq!(stopped.status, LocalServerStatus::Stopped);
        assert_eq!(stopped.error_code, None);
        assert_eq!(stopped.last_error, None);
        let after_stop = fake.trace();
        let names: Vec<String> = after_stop.iter().map(|event| event.event.clone()).collect();
        let stdin_index = names
            .iter()
            .position(|name| name == "stdin-eof")
            .expect("stdin-eof trace");
        let shutdown_index = names
            .iter()
            .position(|name| name == "shutdown")
            .expect("shutdown trace");
        assert!(stdin_index < shutdown_index);
        assert!(!names.contains(&"SIGINT".to_string()));
        assert!(!names.contains(&"SIGTERM".to_string()));
        wait_for_pid_dead(listen_event.pid, 2000).await;
        assert_eq!(fake.state_file()["status"], json!("stopped"));
        let restarted = fake.supervisor.start().await;
        assert_eq!(restarted.status, LocalServerStatus::Running);
        assert_eq!(fake.env_calls.load(Ordering::SeqCst), 2);
        fake.supervisor.stop().await;
    });
}

#[test]
fn creates_supervisors_through_the_factory() {
    let root = temp_root("factory");
    let server_dir = root.join("server");
    fs::create_dir_all(&server_dir).expect("server dir");
    let env_provider: poph_desktop_tauri_core::local::supervisor::EnvProvider =
        Arc::new(|| Ok(LocalServerEnv::new()));
    let supervisor = create_local_server_supervisor(SupervisorOptions::new(
        fake_serve(),
        server_dir.join("poph.toml").to_string_lossy().into_owned(),
        server_dir.to_string_lossy().into_owned(),
        7480,
        env_provider,
    ));
    assert_eq!(supervisor.get_state().status, LocalServerStatus::Stopped);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn fails_with_port_in_use_before_spawning_when_port_is_occupied() {
    let blocker = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
    let port = blocker.local_addr().expect("addr").port();
    let fake = setup_fake(SetupOptions {
        port: Some(port),
        ..SetupOptions::default()
    });
    let rt = runtime();
    rt.block_on(async {
        let state = fake.supervisor.start().await;
        assert_eq!(state.status, LocalServerStatus::Failed);
        assert_eq!(state.error_code, Some(SupervisorErrorCode::PortInUse));
        assert!(
            state
                .last_error
                .as_deref()
                .is_some_and(|error| error.contains("already in use"))
        );
        assert!(!fake.trace().iter().any(|event| event.event == "start"));
        let persisted = fake.state_file();
        assert_eq!(persisted["status"], json!("failed"));
        assert!(
            persisted["lastError"]
                .as_str()
                .is_some_and(|error| error.contains("already in use"))
        );
    });
    drop(blocker);
}

#[test]
fn maps_bind_failure_reported_by_server_to_port_in_use_without_restarting() {
    let fake = setup_fake(SetupOptions {
        env: vec![("FAKE_SERVE_MODE".to_string(), "port-busy".to_string())],
        supervisor: SupervisorOverrides {
            backoff_ms: Some(vec![20, 20, 20, 20, 20]),
            ..SupervisorOverrides::default()
        },
        ..SetupOptions::default()
    });
    let rt = runtime();
    rt.block_on(async {
        let state = fake.supervisor.start().await;
        assert_eq!(state.status, LocalServerStatus::Failed);
        assert_eq!(state.error_code, Some(SupervisorErrorCode::PortInUse));
        assert!(
            state
                .last_error
                .as_deref()
                .is_some_and(|error| error.contains("already in use"))
        );
        tokio::time::sleep(Duration::from_millis(150)).await;
        let starts = fake
            .trace()
            .into_iter()
            .filter(|event| event.event == "start")
            .count();
        assert_eq!(starts, 1);
        assert_eq!(
            fake.supervisor.get_state().status,
            LocalServerStatus::Failed
        );
    });
}

#[test]
fn fails_with_health_timeout_when_healthz_never_answers_200() {
    let fake = setup_fake(SetupOptions {
        env: vec![("FAKE_SERVE_MODE".to_string(), "health-fail".to_string())],
        supervisor: SupervisorOverrides {
            health_timeout_ms: Some(1500),
            health_poll_ms: Some(20),
            health_request_timeout_ms: Some(100),
            stop_timeout_ms: Some(100),
            kill_timeout_ms: Some(60),
            quit_timeout_ms: Some(300),
            ..SupervisorOverrides::default()
        },
        ..SetupOptions::default()
    });
    let rt = runtime();
    rt.block_on(async {
        let started = Instant::now();
        let state = fake.supervisor.start().await;
        assert!(started.elapsed() < Duration::from_millis(3000));
        assert_eq!(state.status, LocalServerStatus::Failed);
        assert_eq!(state.error_code, Some(SupervisorErrorCode::HealthTimeout));
        assert!(
            state
                .last_error
                .as_deref()
                .is_some_and(|error| error.contains("did not become healthy"))
        );
        let trace = fake.trace();
        assert!(trace.iter().any(|event| event.event == "health-request"));
        assert!(!trace.iter().any(|event| event.event == "ui-config-request"));
        let pid = trace
            .iter()
            .find(|event| event.event == "listen")
            .map(|event| event.pid)
            .unwrap_or(0);
        wait_for_pid_dead(pid, 2000).await;
        assert_eq!(fake.state_file()["status"], json!("failed"));
    });
}

#[test]
fn requires_ui_config_before_reporting_running() {
    let fake = setup_fake(SetupOptions {
        env: vec![("FAKE_SERVE_MODE".to_string(), "ui-config-fail".to_string())],
        supervisor: SupervisorOverrides {
            health_timeout_ms: Some(1500),
            health_poll_ms: Some(20),
            health_request_timeout_ms: Some(100),
            stop_timeout_ms: Some(100),
            kill_timeout_ms: Some(60),
            quit_timeout_ms: Some(300),
            ..SupervisorOverrides::default()
        },
        ..SetupOptions::default()
    });
    let rt = runtime();
    rt.block_on(async {
        let state = fake.supervisor.start().await;
        assert_eq!(state.status, LocalServerStatus::Failed);
        assert_eq!(state.error_code, Some(SupervisorErrorCode::HealthTimeout));
        let trace = fake.trace();
        assert!(trace.iter().any(|event| event.event == "health-request"));
        assert!(trace.iter().any(|event| event.event == "ui-config-request"));
        let pid = trace
            .iter()
            .find(|event| event.event == "listen")
            .map(|event| event.pid)
            .unwrap_or(0);
        wait_for_pid_dead(pid, 2000).await;
    });
}

#[test]
fn restarts_once_after_a_crash_and_returns_to_running() {
    let root = temp_root("crash-once-marker");
    let marker = root.join("crash-once").to_string_lossy().into_owned();
    let states: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let collected = states.clone();
    let listener: Arc<dyn Fn(&SupervisorState) + Send + Sync> = Arc::new(move |state| {
        collected
            .lock()
            .expect("states")
            .push(state.status.as_str().to_string());
    });
    let fake = setup_fake(SetupOptions {
        env: vec![("FAKE_SERVE_CRASH_ONCE_FILE".to_string(), marker)],
        supervisor: SupervisorOverrides {
            backoff_ms: Some(vec![60, 60, 60, 60, 60]),
            on_state_change: Some(listener),
            ..SupervisorOverrides::default()
        },
        ..SetupOptions::default()
    });
    let rt = runtime();
    rt.block_on(async {
        let initial = fake.supervisor.start().await;
        assert_eq!(initial.status, LocalServerStatus::Running);
        let recovered = wait_for(6000, || {
            let starts: Vec<TraceEvent> = fake
                .trace()
                .into_iter()
                .filter(|event| event.event == "start")
                .collect();
            if starts.len() < 2
                || fake.supervisor.get_state().status != LocalServerStatus::Running
                || !states
                    .lock()
                    .expect("states")
                    .contains(&"restarting".to_string())
            {
                return None;
            }
            Some(starts)
        })
        .await;
        assert_eq!(recovered.len(), 2);
        assert_ne!(recovered[0].pid, recovered[1].pid);
        assert!(
            states
                .lock()
                .expect("states")
                .contains(&"restarting".to_string())
        );
        wait_for_pid_dead(recovered[0].pid, 2000).await;
        let state = fake.supervisor.get_state();
        assert_eq!(state.status, LocalServerStatus::Running);
        assert_eq!(state.error_code, None);
        assert_eq!(state.last_error, None);
        fake.supervisor.stop().await;
        wait_for_pid_dead(recovered[1].pid, 2000).await;
    });
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn backs_off_and_gives_up_after_five_crashes_in_the_window() {
    let states: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let collected = states.clone();
    let listener: Arc<dyn Fn(&SupervisorState) + Send + Sync> = Arc::new(move |state| {
        collected
            .lock()
            .expect("states")
            .push(state.status.as_str().to_string());
    });
    let fake = setup_fake(SetupOptions {
        env: vec![("FAKE_SERVE_CRASH_AFTER_MS".to_string(), "15".to_string())],
        supervisor: SupervisorOverrides {
            backoff_ms: Some(vec![40, 60, 80, 100, 120]),
            max_crashes: Some(5),
            crash_window_ms: Some(5000),
            health_timeout_ms: Some(3000),
            on_state_change: Some(listener),
            ..SupervisorOverrides::default()
        },
        ..SetupOptions::default()
    });
    let rt = runtime();
    rt.block_on(async {
        fake.supervisor.start().await;
        let failed = wait_for(8000, || {
            let state = fake.supervisor.get_state();
            if state.status == LocalServerStatus::Failed {
                Some(state)
            } else {
                None
            }
        })
        .await;
        assert_eq!(failed.error_code, Some(SupervisorErrorCode::CrashLoop));
        assert!(
            failed
                .last_error
                .as_deref()
                .is_some_and(|error| error.contains("crashed 5 times"))
        );
        let trace = fake.trace();
        let starts: Vec<&TraceEvent> = trace
            .iter()
            .filter(|event| event.event == "start")
            .collect();
        let crashes: Vec<&TraceEvent> = trace
            .iter()
            .filter(|event| event.event == "crash")
            .collect();
        assert_eq!(starts.len(), 5);
        assert_eq!(crashes.len(), 5);
        let delays = [40u64, 60, 80, 100];
        for (index, delay) in delays.iter().enumerate() {
            let gap = starts[index + 1].at.saturating_sub(crashes[index].at);
            assert!(gap + 10 >= *delay, "gap {gap} for delay {delay}");
        }
        assert!(
            states
                .lock()
                .expect("states")
                .contains(&"restarting".to_string())
        );
        assert!(failed.recent_log.len() <= 40);
        assert!(!failed.recent_log.is_empty());
        let recent = failed.recent_log.join("\n");
        assert!(recent.contains("simulated crash"));
        for secret in [LLM_SECRET, SHARED_SECRET, BEARER_TOKEN, API_KEY] {
            assert!(!recent.contains(secret));
        }
        assert!(recent.contains("[redacted]"));
        let persisted = fake.state_file();
        assert_eq!(persisted["status"], json!("failed"));
        assert!(
            persisted["lastError"]
                .as_str()
                .is_some_and(|error| error.contains("crashed 5 times"))
        );
    });
}

#[test]
fn prunes_crashes_that_fall_outside_the_rolling_window() {
    let fake = setup_fake(SetupOptions {
        env: vec![("FAKE_SERVE_CRASH_AFTER_MS".to_string(), "10".to_string())],
        supervisor: SupervisorOverrides {
            backoff_ms: Some(vec![5]),
            max_crashes: Some(5),
            crash_window_ms: Some(50),
            health_timeout_ms: Some(3000),
            ..SupervisorOverrides::default()
        },
        ..SetupOptions::default()
    });
    let rt = runtime();
    rt.block_on(async {
        fake.supervisor.start().await;
        wait_for(12000, || {
            let starts = fake
                .trace()
                .into_iter()
                .filter(|event| event.event == "start")
                .count();
            if starts >= 6 { Some(()) } else { None }
        })
        .await;
        assert_ne!(
            fake.supervisor.get_state().status,
            LocalServerStatus::Failed
        );
        fake.supervisor.stop().await;
    });
}

#[test]
#[cfg(unix)]
fn waits_for_stdin_eof_before_signalling_sigint_on_unix() {
    let fake = setup_fake(SetupOptions {
        env: vec![("FAKE_SERVE_IGNORE_STDIN_EOF".to_string(), "1".to_string())],
        supervisor: SupervisorOverrides {
            stop_timeout_ms: Some(150),
            kill_timeout_ms: Some(100),
            quit_timeout_ms: Some(400),
            ..SupervisorOverrides::default()
        },
        ..SetupOptions::default()
    });
    let rt = runtime();
    rt.block_on(async {
        fake.supervisor.start().await;
        let stopped = fake.supervisor.stop().await;
        assert_eq!(stopped.status, LocalServerStatus::Stopped);
        let trace = fake.trace();
        let stdin_event = trace
            .iter()
            .find(|event| event.event == "stdin-eof")
            .expect("stdin-eof");
        let sigint_event = trace
            .iter()
            .find(|event| event.event == "SIGINT")
            .expect("SIGINT");
        assert!(!trace.iter().any(|event| event.event == "SIGTERM"));
        assert!(sigint_event.at.saturating_sub(stdin_event.at) >= 110);
        let pid = trace
            .iter()
            .find(|event| event.event == "listen")
            .map(|event| event.pid)
            .unwrap_or(0);
        wait_for_pid_dead(pid, 2000).await;
    });
}

#[test]
fn kills_the_child_when_it_ignores_stdin_eof_and_sigint() {
    let fake = setup_fake(SetupOptions {
        env: vec![
            ("FAKE_SERVE_IGNORE_STDIN_EOF".to_string(), "1".to_string()),
            ("FAKE_SERVE_IGNORE_SIGINT".to_string(), "1".to_string()),
        ],
        supervisor: SupervisorOverrides {
            stop_timeout_ms: Some(80),
            kill_timeout_ms: Some(80),
            quit_timeout_ms: Some(300),
            ..SupervisorOverrides::default()
        },
        ..SetupOptions::default()
    });
    let rt = runtime();
    rt.block_on(async {
        fake.supervisor.start().await;
        let started = Instant::now();
        let stopped = fake.supervisor.stop().await;
        let elapsed = started.elapsed();
        assert_eq!(stopped.status, LocalServerStatus::Stopped);
        assert!(elapsed >= Duration::from_millis(70));
        assert!(elapsed < Duration::from_millis(1500));
        let trace = fake.trace();
        assert!(trace.iter().any(|event| event.event == "stdin-eof"));
        #[cfg(unix)]
        assert!(trace.iter().any(|event| event.event == "SIGINT"));
        let pid = trace
            .iter()
            .find(|event| event.event == "listen")
            .map(|event| event.pid)
            .unwrap_or(0);
        wait_for_pid_dead(pid, 1500).await;
    });
}

#[test]
fn bounds_stop_for_quit_when_child_ignores_every_graceful_signal() {
    let fake = setup_fake(SetupOptions {
        env: vec![
            ("FAKE_SERVE_IGNORE_STDIN_EOF".to_string(), "1".to_string()),
            ("FAKE_SERVE_IGNORE_SIGINT".to_string(), "1".to_string()),
        ],
        supervisor: SupervisorOverrides {
            stop_timeout_ms: Some(5000),
            kill_timeout_ms: Some(5000),
            quit_timeout_ms: Some(200),
            ..SupervisorOverrides::default()
        },
        ..SetupOptions::default()
    });
    let rt = runtime();
    rt.block_on(async {
        fake.supervisor.start().await;
        let started = Instant::now();
        let stopped = fake.supervisor.stop_for_quit().await;
        let elapsed = started.elapsed();
        assert_eq!(stopped.status, LocalServerStatus::Stopped);
        assert!(elapsed < Duration::from_millis(800));
        let pid = fake
            .trace()
            .iter()
            .find(|event| event.event == "listen")
            .map(|event| event.pid)
            .unwrap_or(0);
        wait_for_pid_dead(pid, 1500).await;
    });
}

#[test]
fn rotates_captured_log_and_keeps_secrets_out_of_files_and_recent_lines() {
    let fake = setup_fake(SetupOptions {
        env: vec![
            ("FAKE_SERVE_LOG_LINES".to_string(), "60".to_string()),
            ("FAKE_SERVE_PAD".to_string(), "20".to_string()),
        ],
        supervisor: SupervisorOverrides {
            log_max_bytes: Some(400),
            log_max_files: Some(3),
            recent_lines: Some(40),
            ..SupervisorOverrides::default()
        },
        ..SetupOptions::default()
    });
    let rt = runtime();
    rt.block_on(async {
        fake.supervisor.start().await;
        let archive_two = format!("{}.2", fake.log_path.display());
        wait_for(3000, || {
            if Path::new(&archive_two).exists() {
                Some(())
            } else {
                None
            }
        })
        .await;
        wait_for(3000, || {
            fs::read_to_string(&fake.log_path)
                .ok()
                .filter(|content| content.contains("[redacted]"))
                .map(|_| ())
        })
        .await;
        let logs_dir = fake.server_dir.join("logs");
        let mut files: Vec<String> = fs::read_dir(&logs_dir)
            .expect("logs dir")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        files.sort();
        assert_eq!(files, vec!["poph.log", "poph.log.1", "poph.log.2"]);
        assert!(!logs_dir.join("poph.log.3").exists());
        for name in &files {
            let size = fs::metadata(logs_dir.join(name)).expect("meta").len();
            assert!(size <= 400);
        }
        let combined: String = files
            .iter()
            .map(|name| fs::read_to_string(logs_dir.join(name)).expect("log"))
            .collect();
        assert!(combined.contains("[redacted]"));
        for secret in [LLM_SECRET, SHARED_SECRET, BEARER_TOKEN, API_KEY] {
            assert!(!combined.contains(secret));
        }
        let recent = fake.supervisor.get_state().recent_log;
        assert_eq!(recent.len(), 40);
        let recent_text = recent.join("\n");
        assert!(recent_text.contains("[redacted]"));
        for secret in [LLM_SECRET, SHARED_SECRET, BEARER_TOKEN, API_KEY] {
            assert!(!recent_text.contains(secret));
        }
        fake.supervisor.stop().await;
    });
}
