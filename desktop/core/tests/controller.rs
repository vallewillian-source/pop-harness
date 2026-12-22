use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use poph_desktop_tauri_core::local::controller::{
    BinaryPathResolution, LocalControllerOptions, LocalFolderKind, LocalLlmTestInput,
    LocalLlmTestResult, LocalOpenFolderResult, LocalServerController, LocalSettingsErrorCode,
    LocalSettingsSetResult, LocalSettingsStore, LocalTokenErrorCode, LocalTokenResult,
    SupervisorLike, parse_local_settings_update,
};
use poph_desktop_tauri_core::local::llm_test::LlmHttpClient;
use poph_desktop_tauri_core::local::paths::{ServerPaths, ServerPlatform, build_server_paths};
use poph_desktop_tauri_core::local::provisioner::{
    CancelToken, ProvisionError, ProvisionOptions, ProvisionStepOutcome, parse_config_facts,
};
use poph_desktop_tauri_core::local::secrets::{SecretsOptions, load_secrets, save_secrets};
use poph_desktop_tauri_core::local::state::{read_local_server_state, write_local_server_state};
use poph_desktop_tauri_core::local::supervisor::{
    StateListener, SupervisorOptions, SupervisorState,
};
use poph_desktop_tauri_core::local::types::{
    DEFAULT_LLM_KEY_ENV, LocalServerEnv, LocalServerState, LocalServerStatus, PROVISION_STEP_IDS,
    ProvisionStepId,
};
use poph_desktop_tauri_core::probe::{HttpError, HttpErrorKind, HttpResponse};
use poph_desktop_tauri_core::settings::{
    LocalSettings, ServerKind, Settings, SettingsError, default_local_settings, empty_settings,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const API_KEY: &str = "sk-controller-secret-123456";

fn fake_poph() -> String {
    env!("CARGO_BIN_EXE_fake-poph").to_string()
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempPaths {
    root: PathBuf,
    paths: ServerPaths,
}

impl Drop for TempPaths {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn make_paths(label: &str) -> TempPaths {
    let serial = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
    let root = std::env::temp_dir().join(format!(
        "poph-tauri-ctrl-{}-{}-{}",
        label,
        std::process::id(),
        serial
    ));
    let paths = build_server_paths(
        &root.join("server").to_string_lossy(),
        ServerPlatform::Linux,
    );
    fs::create_dir_all(&paths.server_dir).expect("server dir");
    fs::create_dir_all(&paths.data_dir).expect("data dir");
    fs::create_dir_all(&paths.logs_dir).expect("logs dir");
    TempPaths { root, paths }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
}

fn parent_env(root: &Path) -> LocalServerEnv {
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
        "TMPDIR".to_string(),
        root.join("tmp").to_string_lossy().into_owned(),
    );
    env.insert("LANG".to_string(), "C.UTF-8".to_string());
    env.insert("NODE_OPTIONS".to_string(), "--inspect".to_string());
    env.insert("ELECTRON_RUN_AS_NODE".to_string(), "1".to_string());
    env
}

struct FakeStore {
    settings: Mutex<Settings>,
    write_failure: AtomicBool,
    local_writes: Mutex<Vec<LocalSettings>>,
}

impl FakeStore {
    fn new() -> Self {
        Self {
            settings: Mutex::new(empty_settings()),
            write_failure: AtomicBool::new(false),
            local_writes: Mutex::new(Vec::new()),
        }
    }

    fn settings_snapshot(&self) -> Settings {
        self.settings.lock().expect("settings").clone()
    }

    fn set_settings(&self, settings: Settings) {
        *self.settings.lock().expect("settings") = settings;
    }

    fn local_writes(&self) -> Vec<LocalSettings> {
        self.local_writes.lock().expect("local writes").clone()
    }

    fn set_write_failure(&self, value: bool) {
        self.write_failure.store(value, Ordering::SeqCst);
    }
}

impl LocalSettingsStore for FakeStore {
    fn get(&self) -> Settings {
        self.settings.lock().expect("settings").clone()
    }

    fn set_local_settings(&self, local: LocalSettings) -> Result<Settings, SettingsError> {
        if self.write_failure.load(Ordering::SeqCst) {
            return Err(SettingsError::Io("write failed".to_string()));
        }
        self.local_writes.lock().expect("local writes").push(local);
        let mut settings = self.settings.lock().expect("settings");
        settings.local = local;
        Ok(settings.clone())
    }

    fn set_server_kind(&self, server_kind: Option<ServerKind>) -> Result<Settings, SettingsError> {
        if self.write_failure.load(Ordering::SeqCst) {
            return Err(SettingsError::Io("write failed".to_string()));
        }
        let mut settings = self.settings.lock().expect("settings");
        if server_kind == Some(ServerKind::Local) {
            settings.server = None;
        }
        settings.server_kind = server_kind;
        Ok(settings.clone())
    }
}

struct FakeSupervisor {
    state: Mutex<SupervisorState>,
    start_calls: AtomicUsize,
    stop_calls: AtomicUsize,
    stop_for_quit_calls: AtomicUsize,
    start_error: Mutex<Option<String>>,
    listeners: Mutex<Vec<StateListener>>,
}

impl FakeSupervisor {
    fn new(options: &SupervisorOptions) -> Self {
        Self {
            state: Mutex::new(SupervisorState {
                status: LocalServerStatus::Stopped,
                port: u32::from(options.port),
                version: Some("0.3.0".to_string()),
                last_error: None,
                updated_at: None,
                completed_steps: Vec::new(),
                error_code: None,
                recent_log: Vec::new(),
            }),
            start_calls: AtomicUsize::new(0),
            stop_calls: AtomicUsize::new(0),
            stop_for_quit_calls: AtomicUsize::new(0),
            start_error: Mutex::new(None),
            listeners: Mutex::new(Vec::new()),
        }
    }

    fn set_start_error(&self, message: &str) {
        *self.start_error.lock().expect("start error") = Some(message.to_string());
    }

    fn emit(&self) {
        let snapshot = self.get_state();
        let listeners = self.listeners.lock().expect("listeners").clone();
        for listener in listeners {
            listener(&snapshot);
        }
    }
}

#[async_trait]
impl SupervisorLike for FakeSupervisor {
    fn get_state(&self) -> SupervisorState {
        self.state.lock().expect("state").clone()
    }

    async fn start(&self) -> Result<SupervisorState, String> {
        self.start_calls.fetch_add(1, Ordering::SeqCst);
        if let Some(error) = self.start_error.lock().expect("start error").clone() {
            return Err(error);
        }
        {
            let mut state = self.state.lock().expect("state");
            state.status = LocalServerStatus::Running;
            state.last_error = None;
        }
        self.emit();
        Ok(self.get_state())
    }

    async fn stop(&self) -> Result<SupervisorState, String> {
        self.stop_calls.fetch_add(1, Ordering::SeqCst);
        self.state.lock().expect("state").status = LocalServerStatus::Stopped;
        self.emit();
        Ok(self.get_state())
    }

    async fn stop_for_quit(&self) -> Result<SupervisorState, String> {
        self.stop_for_quit_calls.fetch_add(1, Ordering::SeqCst);
        self.state.lock().expect("state").status = LocalServerStatus::Stopped;
        self.emit();
        Ok(self.get_state())
    }

    fn on_state_change(&self, listener: StateListener) -> u64 {
        let mut listeners = self.listeners.lock().expect("listeners");
        listeners.push(listener);
        listeners.len() as u64
    }

    fn remove_listener(&self, id: u64) {
        let mut listeners = self.listeners.lock().expect("listeners");
        if id >= 1 && (id as usize) <= listeners.len() {
            listeners.remove(id as usize - 1);
        }
    }
}

#[derive(Clone)]
struct CapturedSupervisor {
    options: SupervisorOptions,
    supervisor: Arc<FakeSupervisor>,
}

struct Harness {
    temp: TempPaths,
    store: Arc<FakeStore>,
    captured: Arc<Mutex<Vec<CapturedSupervisor>>>,
    provision_calls: Arc<Mutex<Vec<(ProvisionStepId, ProvisionOptions)>>>,
    controller: Arc<LocalServerController>,
}

impl Harness {
    fn paths(&self) -> &ServerPaths {
        &self.temp.paths
    }
}

fn create_harness(label: &str, customize: impl FnOnce(&mut LocalControllerOptions)) -> Harness {
    let temp = make_paths(label);
    let store = Arc::new(FakeStore::new());
    let captured: Arc<Mutex<Vec<CapturedSupervisor>>> = Arc::new(Mutex::new(Vec::new()));
    let provision_calls: Arc<Mutex<Vec<(ProvisionStepId, ProvisionOptions)>>> =
        Arc::new(Mutex::new(Vec::new()));
    let mut options = LocalControllerOptions::new(
        temp.paths.clone(),
        store.clone() as Arc<dyn LocalSettingsStore>,
    )
    .with_platform(ServerPlatform::Linux)
    .with_parent_env(parent_env(&temp.root))
    .with_secrets(SecretsOptions::file_only())
    .with_resolve_binary(Arc::new(|| BinaryPathResolution::Ok { path: fake_poph() }))
    .with_open_path(Arc::new(|_| Ok(())));
    let captured_clone = captured.clone();
    options.create_supervisor = Some(Arc::new(move |supervisor_options: SupervisorOptions| {
        let supervisor = Arc::new(FakeSupervisor::new(&supervisor_options));
        captured_clone
            .lock()
            .expect("captured")
            .push(CapturedSupervisor {
                options: supervisor_options,
                supervisor: supervisor.clone(),
            });
        supervisor as Arc<dyn SupervisorLike>
    }));
    let calls_clone = provision_calls.clone();
    let state_path = temp.paths.state_path.clone();
    options.provision_step = Some(Arc::new(move |step, provision_options| {
        calls_clone
            .lock()
            .expect("provision calls")
            .push((step, provision_options));
        let mut next = read_local_server_state(Path::new(&state_path));
        if !next.completed_steps.contains(&step) {
            next.completed_steps.push(step);
        }
        next.updated_at = Some("2026-12-20T00:00:00.000Z".to_string());
        let _ = write_local_server_state(Path::new(&state_path), &next);
        Box::pin(async move {
            Ok(ProvisionStepOutcome {
                step,
                ok: true,
                skipped: false,
                cancelled: false,
                output: "ok".to_string(),
                error: None,
                state: next,
            })
        })
    }));
    customize(&mut options);
    let controller = Arc::new(LocalServerController::new(options));
    Harness {
        temp,
        store,
        captured,
        provision_calls,
        controller,
    }
}

fn write_config(paths: &ServerPaths, port: u16, llm: bool, locale: &str) {
    let input = PophTomlInput {
        address: None,
        port,
        data_directory: paths.data_dir.clone(),
        default_locale: locale.to_string(),
        llm: llm.then(|| poph_desktop_tauri_core::local::types::LlmProviderInput {
            url_base: "https://llm.example.test/v1".to_string(),
            model: "model-a".to_string(),
            key_env: None,
        }),
        global_token_hash: None,
        global_token_label: None,
    };
    let rendered = poph_desktop_tauri_core::local::config_file::render_poph_toml(&input);
    fs::write(&paths.config_path, rendered).expect("config");
}

use poph_desktop_tauri_core::local::config_file::PophTomlInput;

fn write_secrets(paths: &ServerPaths, admin_token: Option<&str>, llm_key: Option<&str>) {
    let record = poph_desktop_tauri_core::local::secrets::SecretsRecord {
        cipher_key: STANDARD.encode([7u8; 32]),
        llm_key: llm_key.map(str::to_string),
        admin_token: admin_token.map(str::to_string),
    };
    save_secrets(
        Path::new(&paths.secrets_path),
        &record,
        &SecretsOptions::file_only(),
    )
    .expect("seed secrets");
}

fn free_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
    listener.local_addr().expect("addr").port()
}

fn state_all_steps(port: u16) -> LocalServerState {
    LocalServerState {
        status: LocalServerStatus::Stopped,
        port: Some(u32::from(port)),
        version: Some("0.3.0".to_string()),
        last_error: None,
        updated_at: None,
        completed_steps: PROVISION_STEP_IDS.to_vec(),
    }
}

#[test]
fn loads_persisted_state_config_facts_and_local_preferences() {
    let temp = make_paths("load");
    write_config(&temp.paths, 7482, true, "pt-BR");
    write_local_server_state(
        Path::new(&temp.paths.state_path),
        &LocalServerState {
            status: LocalServerStatus::Stopped,
            port: Some(7482),
            version: Some("0.3.0".to_string()),
            last_error: None,
            updated_at: Some("2026-12-20T00:00:00.000Z".to_string()),
            completed_steps: vec![ProvisionStepId::Check, ProvisionStepId::Config],
        },
    )
    .expect("state");
    write_secrets(&temp.paths, Some("poph_gt_saved"), Some(API_KEY));
    let store = Arc::new(FakeStore::new());
    store.set_settings(Settings {
        schema: 2,
        server: None,
        server_kind: None,
        window: poph_desktop_tauri_core::settings::WindowState {
            bounds: None,
            maximized: false,
        },
        local: LocalSettings {
            start_at_login: true,
            keep_running: true,
        },
    });
    let controller = LocalServerController::new(
        LocalControllerOptions::new(temp.paths.clone(), store.clone())
            .with_platform(ServerPlatform::Linux)
            .with_secrets(SecretsOptions::file_only())
            .with_resolve_binary(Arc::new(|| BinaryPathResolution::Ok { path: fake_poph() })),
    );
    assert_eq!(
        controller.get_state(),
        LocalServerState {
            status: LocalServerStatus::Stopped,
            port: Some(7482),
            version: Some("0.3.0".to_string()),
            last_error: None,
            updated_at: Some("2026-12-20T00:00:00.000Z".to_string()),
            completed_steps: vec![ProvisionStepId::Check, ProvisionStepId::Config],
        }
    );
    let settings = controller.get_settings();
    assert!(settings.start_at_login);
    assert!(settings.keep_running);
    assert_eq!(settings.setup.organization_name, None);
    assert_eq!(settings.setup.department_name, None);
    assert_eq!(settings.setup.default_locale.as_deref(), Some("pt-BR"));
    assert_eq!(
        settings.setup.llm_url_base.as_deref(),
        Some("https://llm.example.test/v1")
    );
    assert_eq!(settings.setup.llm_model.as_deref(), Some("model-a"));
    assert!(settings.setup.install_model);
    assert!(settings.setup.has_llm_key);
    assert_eq!(
        controller.local_origin().as_deref(),
        Some("http://127.0.0.1:7482")
    );
    assert!(!controller.configured());
    assert_eq!(
        controller.reveal_token(),
        LocalTokenResult::Ok {
            token: "poph_gt_saved".to_string()
        }
    );
}

#[test]
fn reports_configured_only_with_every_step_config_file_and_admin_token() {
    let temp = make_paths("configured");
    let build = || {
        LocalServerController::new(
            LocalControllerOptions::new(
                temp.paths.clone(),
                Arc::new(FakeStore::new()) as Arc<dyn LocalSettingsStore>,
            )
            .with_platform(ServerPlatform::Linux)
            .with_secrets(SecretsOptions::file_only())
            .with_resolve_binary(Arc::new(|| BinaryPathResolution::Ok { path: fake_poph() })),
        )
    };
    assert!(!build().configured());
    write_local_server_state(Path::new(&temp.paths.state_path), &state_all_steps(7480))
        .expect("state");
    assert!(!build().configured());
    write_config(&temp.paths, 7480, false, "en-US");
    assert!(!build().configured());
    write_secrets(&temp.paths, None, None);
    assert!(!build().configured());
    write_secrets(&temp.paths, Some("poph_gt_admin"), None);
    assert!(build().configured());
}

#[test]
fn returns_defensive_copies_of_the_state() {
    let harness = create_harness("copy", |_| {});
    let mut first = harness.controller.get_state();
    first.completed_steps.push(ProvisionStepId::Check);
    assert!(harness.controller.get_state().completed_steps.is_empty());
}

#[test]
fn validates_settings_shapes_at_parser_and_semantics_at_controller() {
    let harness = create_harness("settings-invalid", |_| {});
    assert!(parse_local_settings_update(&json!(null)).is_none());
    assert!(parse_local_settings_update(&json!([])).is_none());
    assert!(parse_local_settings_update(&json!({"unknown": true})).is_none());
    assert!(parse_local_settings_update(&json!({"startAtLogin": "yes"})).is_none());
    assert!(parse_local_settings_update(&json!({"setup": null})).is_none());
    assert!(parse_local_settings_update(&json!({"setup": {"unknown": 1}})).is_none());
    assert!(parse_local_settings_update(&json!({"setup": {"llmApiKey": 5}})).is_none());
    for update in [
        json!({"setup": {"defaultLocale": "fr-FR"}}),
        json!({"setup": {"llmUrlBase": "ftp://llm.example/v1"}}),
        json!({"setup": {"llmUrlBase": "https://user:pass@llm.example/v1"}}),
        json!({"setup": {"llmUrlBase": "https://llm.example/v1?x=1"}}),
        json!({"setup": {"llmUrlBase": "not a url"}}),
    ] {
        assert_eq!(
            harness.controller.set_settings(&update),
            LocalSettingsSetResult::Err {
                code: LocalSettingsErrorCode::InvalidSettings
            }
        );
    }
    assert!(harness.store.local_writes().is_empty());
    assert!(!Path::new(&harness.paths().secrets_path).exists());
}

#[test]
fn updates_preferences_and_setup_inputs_and_stores_api_key_only_in_secrets() {
    let harness = create_harness("settings-update", |_| {});
    let result = harness.controller.set_settings(&json!({
        "startAtLogin": true,
        "keepRunning": true,
        "setup": {
            "organizationName": "  Acme Support  ",
            "departmentName": "Support",
            "defaultLocale": "pt-BR",
            "llmUrlBase": " https://llm.example.test/v1 ",
            "llmModel": " model-a ",
            "installModel": false,
            "llmApiKey": API_KEY,
        }
    }));
    let LocalSettingsSetResult::Ok { settings } = result else {
        panic!("expected ok settings");
    };
    assert!(settings.start_at_login);
    assert!(settings.keep_running);
    assert_eq!(
        settings.setup.organization_name.as_deref(),
        Some("Acme Support")
    );
    assert_eq!(settings.setup.department_name.as_deref(), Some("Support"));
    assert_eq!(settings.setup.default_locale.as_deref(), Some("pt-BR"));
    assert_eq!(
        settings.setup.llm_url_base.as_deref(),
        Some("https://llm.example.test/v1")
    );
    assert_eq!(settings.setup.llm_model.as_deref(), Some("model-a"));
    assert!(!settings.setup.install_model);
    assert!(settings.setup.has_llm_key);
    assert_eq!(
        harness.store.local_writes(),
        vec![LocalSettings {
            start_at_login: true,
            keep_running: true,
        }]
    );
    assert!(
        !serde_json::to_string(&harness.store.settings_snapshot())
            .expect("settings json")
            .contains(API_KEY)
    );
    let loaded = load_secrets(
        Path::new(&harness.paths().secrets_path),
        &SecretsOptions::file_only(),
    )
    .expect("load secrets");
    assert_eq!(loaded.record.llm_key.as_deref(), Some(API_KEY));
    let secrets_text = fs::read_to_string(&harness.paths().secrets_path).expect("secrets");
    let envelope: Value = serde_json::from_str(&secrets_text).expect("envelope");
    let payload = STANDARD
        .decode(envelope["payload"].as_str().expect("payload"))
        .expect("payload b64");
    assert!(
        String::from_utf8(payload)
            .expect("payload utf8")
            .contains(API_KEY)
    );
    assert!(harness.controller.get_settings().setup.has_llm_key);
    let cleared = harness
        .controller
        .set_settings(&json!({"setup": {"llmApiKey": null}}));
    let LocalSettingsSetResult::Ok { settings } = cleared else {
        panic!("expected ok clear");
    };
    assert!(!settings.setup.has_llm_key);
    let after_clear = load_secrets(
        Path::new(&harness.paths().secrets_path),
        &SecretsOptions::file_only(),
    )
    .expect("load after clear");
    assert_eq!(after_clear.record.llm_key, None);
}

#[test]
fn reports_write_failed_when_settings_store_fails() {
    let harness = create_harness("write-failed", |_| {});
    harness.store.set_write_failure(true);
    assert_eq!(
        harness
            .controller
            .set_settings(&json!({"startAtLogin": true})),
        LocalSettingsSetResult::Err {
            code: LocalSettingsErrorCode::WriteFailed
        }
    );
    assert!(!harness.controller.get_settings().start_at_login);
}

#[test]
fn notifies_only_when_start_at_login_actually_changes() {
    let seen: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    let collected = seen.clone();
    let harness = create_harness("login-notify", move |options| {
        options.on_start_at_login_change = Some(Arc::new(move |enabled| {
            collected.lock().expect("seen").push(enabled);
        }));
    });
    assert!(matches!(
        harness
            .controller
            .set_settings(&json!({"startAtLogin": false})),
        LocalSettingsSetResult::Ok { .. }
    ));
    assert!(seen.lock().expect("seen").is_empty());
    assert!(matches!(
        harness
            .controller
            .set_settings(&json!({"keepRunning": true})),
        LocalSettingsSetResult::Ok { .. }
    ));
    assert!(seen.lock().expect("seen").is_empty());
    assert!(matches!(
        harness
            .controller
            .set_settings(&json!({"startAtLogin": true})),
        LocalSettingsSetResult::Ok { .. }
    ));
    assert_eq!(*seen.lock().expect("seen"), vec![true]);
    assert!(matches!(
        harness
            .controller
            .set_settings(&json!({"startAtLogin": true})),
        LocalSettingsSetResult::Ok { .. }
    ));
    assert_eq!(*seen.lock().expect("seen"), vec![true]);
    assert!(matches!(
        harness
            .controller
            .set_settings(&json!({"startAtLogin": false})),
        LocalSettingsSetResult::Ok { .. }
    ));
    assert_eq!(*seen.lock().expect("seen"), vec![true, false]);
}

#[test]
fn does_not_notify_start_at_login_when_the_settings_write_fails() {
    let seen: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    let collected = seen.clone();
    let harness = create_harness("login-notify-fail", move |options| {
        options.on_start_at_login_change = Some(Arc::new(move |enabled| {
            collected.lock().expect("seen").push(enabled);
        }));
    });
    harness.store.set_write_failure(true);
    assert_eq!(
        harness
            .controller
            .set_settings(&json!({"startAtLogin": true})),
        LocalSettingsSetResult::Err {
            code: LocalSettingsErrorCode::WriteFailed
        }
    );
    assert!(seen.lock().expect("seen").is_empty());
}

#[test]
fn reports_secrets_unavailable_when_the_secrets_file_cannot_be_written() {
    let harness = create_harness("secrets-unavailable", |_| {});
    fs::create_dir_all(&harness.paths().secrets_path).expect("block secrets");
    assert_eq!(
        harness
            .controller
            .set_settings(&json!({"setup": {"llmApiKey": API_KEY}})),
        LocalSettingsSetResult::Err {
            code: LocalSettingsErrorCode::SecretsUnavailable
        }
    );
}

#[test]
fn reveals_a_token_only_when_the_secrets_file_has_one() {
    let harness = create_harness("reveal", |_| {});
    assert_eq!(
        harness.controller.reveal_token(),
        LocalTokenResult::Err {
            code: LocalTokenErrorCode::SecretsUnavailable
        }
    );
    write_secrets(harness.paths(), None, None);
    assert_eq!(
        harness.controller.reveal_token(),
        LocalTokenResult::Err {
            code: LocalTokenErrorCode::TokenUnavailable
        }
    );
    write_secrets(harness.paths(), Some("poph_gt_reveal"), None);
    assert_eq!(
        harness.controller.reveal_token(),
        LocalTokenResult::Ok {
            token: "poph_gt_reveal".to_string()
        }
    );
}

#[test]
fn rejects_a_step_when_server_binary_cannot_be_resolved() {
    let harness = create_harness("no-binary", |options| {
        options.resolve_binary = Some(Arc::new(|| BinaryPathResolution::Err {
            message: "missing server binary: poph".to_string(),
        }));
    });
    let rt = runtime();
    let result = rt.block_on(harness.controller.run_step(ProvisionStepId::Check));
    assert!(!result.ok);
    let error = result.error.expect("error");
    assert_eq!(error.code, "binary_unavailable");
    assert_eq!(error.message, "missing server binary: poph");
    assert_eq!(error.step, ProvisionStepId::Check);
    assert!(harness.provision_calls.lock().expect("calls").is_empty());
}

#[test]
fn passes_accumulated_setup_inputs_to_each_provisioning_step() {
    let harness = create_harness("setup-inputs", |_| {});
    assert!(matches!(
        harness.controller.set_settings(&json!({
            "setup": {
                "organizationName": "Acme Support",
                "departmentName": "Sales",
                "defaultLocale": "pt-BR",
                "llmUrlBase": "https://llm.example.test/v1",
                "llmModel": "model-a",
                "installModel": false,
                "llmApiKey": API_KEY,
            }
        })),
        LocalSettingsSetResult::Ok { .. }
    ));
    let rt = runtime();
    let checked = rt.block_on(harness.controller.check());
    assert!(checked.ok);
    assert_eq!(checked.state.completed_steps, vec![ProvisionStepId::Check]);
    let calls = harness.provision_calls.lock().expect("calls").clone();
    assert_eq!(calls.len(), 1);
    let (step, options) = &calls[0];
    assert_eq!(*step, ProvisionStepId::Check);
    assert_eq!(options.paths, *harness.paths());
    assert_eq!(options.poph_binary, fake_poph());
    assert_eq!(options.port, None);
    let organization = options.organization.as_ref().expect("organization");
    assert_eq!(organization.name, "Acme Support");
    assert_eq!(organization.department_name.as_deref(), Some("Sales"));
    let llm = options.llm.as_ref().expect("llm");
    assert_eq!(llm.url_base, "https://llm.example.test/v1");
    assert_eq!(llm.model, "model-a");
    assert_eq!(options.default_locale.as_deref(), Some("pt-BR"));
    assert!(options.skip_model);
    assert!(options.signal.is_some());
    assert!(matches!(
        options.secrets,
        SecretsOptions { keyring: None, .. }
    ));
    assert!(!options.parent_env.is_empty());
    assert!(harness.store.settings_snapshot().server.is_none());
    assert_eq!(
        harness.controller.get_state().completed_steps,
        vec![ProvisionStepId::Check]
    );
}

#[test]
fn uses_safe_defaults_when_no_setup_inputs_were_provided() {
    let harness = create_harness("setup-defaults", |_| {});
    let rt = runtime();
    rt.block_on(harness.controller.run_step(ProvisionStepId::Check));
    let calls = harness.provision_calls.lock().expect("calls").clone();
    let (_, options) = &calls[0];
    assert!(options.organization.is_none());
    assert!(options.llm.is_none());
    assert_eq!(options.default_locale.as_deref(), Some("en-US"));
    assert!(!options.skip_model);
}

#[test]
fn refuses_a_second_step_while_one_is_running_and_allows_another_after_it_settles() {
    type Sender = tokio::sync::oneshot::Sender<Result<ProvisionStepOutcome, String>>;
    let holder: Arc<Mutex<Option<Sender>>> = Arc::new(Mutex::new(None));
    let holder_clone = holder.clone();
    let harness = create_harness("busy", move |options| {
        options.provision_step = Some(Arc::new(move |step, _provision_options| {
            let (sender, receiver) = tokio::sync::oneshot::channel();
            *holder_clone.lock().expect("holder") = Some(sender);
            Box::pin(async move {
                let result = receiver.await.map_err(|_| "channel closed".to_string())?;
                let _ = step;
                result
            })
        }));
    });
    let rt = runtime();
    rt.block_on(async {
        let first_controller = harness.controller.clone();
        let first =
            tokio::spawn(async move { first_controller.run_step(ProvisionStepId::Migrate).await });
        let sender = loop {
            if let Some(sender) = holder.lock().expect("holder").take() {
                break sender;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        };
        let state = read_local_server_state(Path::new(&harness.paths().state_path));
        let second = harness.controller.run_step(ProvisionStepId::Check).await;
        assert!(!second.ok);
        assert_eq!(
            second.error.as_ref().map(|error| error.code.as_str()),
            Some("busy")
        );
        sender
            .send(Ok(ProvisionStepOutcome {
                step: ProvisionStepId::Migrate,
                ok: true,
                skipped: false,
                cancelled: false,
                output: "done".to_string(),
                error: None,
                state,
            }))
            .expect("send outcome");
        let outcome = first.await.expect("first join");
        assert!(outcome.ok);
        assert_eq!(outcome.output, "done");
    });
}

#[test]
fn cancels_the_active_step_through_its_abort_signal() {
    let holder: Arc<Mutex<Option<CancelToken>>> = Arc::new(Mutex::new(None));
    let holder_clone = holder.clone();
    let state_path = {
        let harness = create_harness("cancel-placeholder", |_| {});
        harness.paths().state_path.clone()
    };
    let harness = create_harness("cancel", move |options| {
        let state_path = state_path.clone();
        options.provision_step = Some(Arc::new(move |step, provision_options| {
            let token = provision_options.signal.clone().expect("signal");
            *holder_clone.lock().expect("holder") = Some(token.clone());
            let state_path = state_path.clone();
            Box::pin(async move {
                token.cancelled().await;
                Ok(ProvisionStepOutcome {
                    step,
                    ok: false,
                    skipped: false,
                    cancelled: true,
                    output: String::new(),
                    error: Some(ProvisionError {
                        code: "cancelled".to_string(),
                        message: "provisioning cancelled".to_string(),
                        step,
                    }),
                    state: read_local_server_state(Path::new(&state_path)),
                })
            })
        }));
    });
    let rt = runtime();
    rt.block_on(async {
        let controller = harness.controller.clone();
        let running =
            tokio::spawn(async move { controller.run_step(ProvisionStepId::Model).await });
        let token = loop {
            if let Some(token) = holder.lock().expect("holder").clone() {
                break token;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        };
        assert!(!token.is_cancelled());
        harness.controller.cancel();
        assert!(token.is_cancelled());
        let outcome = running.await.expect("running join");
        assert!(!outcome.ok);
        assert!(outcome.cancelled);
        harness.controller.cancel();
    });
}

#[test]
fn turns_an_unexpected_provisioner_failure_into_an_error_outcome() {
    let harness = create_harness("unexpected", |options| {
        options.provision_step = Some(Arc::new(|_step, _options| {
            Box::pin(async { Err("boom".to_string()) })
        }));
    });
    let rt = runtime();
    let result = rt.block_on(harness.controller.run_step(ProvisionStepId::Config));
    assert!(!result.ok);
    let error = result.error.expect("error");
    assert_eq!(error.code, "unexpected_error");
    assert_eq!(error.message, "boom");
    assert_eq!(error.step, ProvisionStepId::Config);
    assert_eq!(
        result.state,
        read_local_server_state(Path::new(&harness.paths().state_path))
    );
}

#[test]
fn runs_real_provisioner_steps_end_to_end_against_fake_poph() {
    let temp = make_paths("e2e");
    let port = free_port();
    write_local_server_state(
        Path::new(&temp.paths.state_path),
        &LocalServerState {
            status: LocalServerStatus::Stopped,
            port: Some(u32::from(port)),
            version: None,
            last_error: None,
            updated_at: None,
            completed_steps: Vec::new(),
        },
    )
    .expect("state");
    let store = Arc::new(FakeStore::new());
    store.set_settings(Settings {
        schema: 2,
        server: None,
        server_kind: None,
        window: poph_desktop_tauri_core::settings::WindowState {
            bounds: None,
            maximized: false,
        },
        local: default_local_settings(),
    });
    let controller = LocalServerController::new(
        LocalControllerOptions::new(temp.paths.clone(), store.clone())
            .with_platform(ServerPlatform::Linux)
            .with_parent_env(parent_env(&temp.root))
            .with_secrets(SecretsOptions::file_only())
            .with_resolve_binary(Arc::new(|| BinaryPathResolution::Ok { path: fake_poph() })),
    );
    assert!(matches!(
        controller.set_settings(&json!({
            "setup": {
                "organizationName": "Acme Support",
                "departmentName": "Support",
                "defaultLocale": "en-US",
                "llmUrlBase": "https://llm.example.test/v1",
                "llmModel": "model-a",
                "installModel": false,
                "llmApiKey": API_KEY,
            }
        })),
        LocalSettingsSetResult::Ok { .. }
    ));
    let rt = runtime();
    rt.block_on(async {
        for step in PROVISION_STEP_IDS {
            let result = controller.run_step(step).await;
            assert!(result.ok, "step {step:?}: {:?}", result.error);
            assert!(!result.output.contains(API_KEY), "step {step:?}");
            let serialized = serde_json::to_string(&result).expect("serialize");
            assert!(!serialized.contains(API_KEY), "step {step:?}");
        }
    });
    let state = controller.get_state();
    assert_eq!(state.completed_steps, PROVISION_STEP_IDS.to_vec());
    assert_eq!(state.port, Some(u32::from(port)));
    assert_eq!(state.version.as_deref(), Some("0.3.0"));
    assert!(controller.configured());
    let config_text = fs::read_to_string(&temp.paths.config_path).expect("config");
    assert!(config_text.contains("url_base = \"https://llm.example.test/v1\""));
    assert!(config_text.contains("model = \"model-a\""));
    assert!(config_text.contains("default_locale = \"en-US\""));
    assert!(!config_text.contains(API_KEY));
    let facts = parse_config_facts(&config_text);
    assert!(
        facts
            .token_hash
            .as_deref()
            .is_some_and(|hash| hash.starts_with("$argon2id$"))
    );
    let state_text = fs::read_to_string(&temp.paths.state_path).expect("state");
    assert!(!state_text.contains(API_KEY));
    assert!(
        !serde_json::to_string(&store.settings_snapshot())
            .expect("settings json")
            .contains(API_KEY)
    );
    let loaded = load_secrets(
        Path::new(&temp.paths.secrets_path),
        &SecretsOptions::file_only(),
    )
    .expect("load secrets");
    assert_eq!(loaded.record.llm_key.as_deref(), Some(API_KEY));
    assert!(
        loaded
            .record
            .admin_token
            .as_deref()
            .is_some_and(|token| token.starts_with("poph_gt_"))
    );
    assert!(matches!(
        controller.reveal_token(),
        LocalTokenResult::Ok { .. }
    ));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&temp.paths.config_path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
}

#[test]
fn fails_clearly_when_starting_without_a_configuration() {
    let harness = create_harness("start-no-config", |_| {});
    let rt = runtime();
    let state = rt.block_on(harness.controller.start());
    assert_eq!(state.status, LocalServerStatus::Failed);
    assert_eq!(
        state.last_error.as_deref(),
        Some("the local server is not configured")
    );
    assert!(harness.captured.lock().expect("captured").is_empty());
    assert!(!harness.controller.is_active());
    assert_eq!(harness.controller.managed_origin(), None);
}

#[test]
fn fails_clearly_when_binary_is_missing_or_secrets_cannot_be_loaded() {
    let missing = create_harness("start-no-binary", |options| {
        options.resolve_binary = Some(Arc::new(|| BinaryPathResolution::Err {
            message: "missing server binary: poph".to_string(),
        }));
    });
    write_config(missing.paths(), 7480, false, "en-US");
    write_secrets(missing.paths(), None, None);
    let rt = runtime();
    assert_eq!(
        rt.block_on(missing.controller.start())
            .last_error
            .as_deref(),
        Some("missing server binary: poph")
    );
    let no_secrets = create_harness("start-no-secrets", |_| {});
    write_config(no_secrets.paths(), 7480, false, "en-US");
    let state = rt.block_on(no_secrets.controller.start());
    assert_eq!(state.status, LocalServerStatus::Failed);
    assert_eq!(
        state.last_error.as_deref(),
        Some("secrets.bin does not exist")
    );
    assert!(no_secrets.captured.lock().expect("captured").is_empty());
}

#[test]
fn starts_stops_restarts_and_builds_a_minimal_child_environment() {
    let harness = create_harness("lifecycle", |_| {});
    write_config(harness.paths(), 7480, false, "en-US");
    write_secrets(harness.paths(), Some("poph_gt_token"), Some(API_KEY));
    let rt = runtime();
    rt.block_on(async {
        let started = harness.controller.start().await;
        assert_eq!(started.status, LocalServerStatus::Running);
        assert_eq!(started.port, Some(7480));
        let captured = harness.captured.lock().expect("captured").clone();
        assert_eq!(captured.len(), 1);
        let entry = &captured[0];
        assert_eq!(entry.options.binary_path, fake_poph());
        assert_eq!(entry.options.config_path, harness.paths().config_path);
        assert_eq!(entry.options.server_dir, harness.paths().server_dir);
        assert_eq!(entry.options.port, 7480);
        assert_eq!(
            entry.options.state_path.as_deref(),
            Some(harness.paths().state_path.as_str())
        );
        assert_eq!(
            entry.options.log_path.as_deref(),
            Some(harness.paths().log_path.as_str())
        );
        assert_eq!(entry.options.platform, ServerPlatform::Linux);
        let env = (entry.options.env)().expect("env");
        assert_eq!(
            env.get("POPH_CIPHER_KEY").map(String::as_str),
            Some(STANDARD.encode([7u8; 32]).as_str())
        );
        assert_eq!(
            env.get(DEFAULT_LLM_KEY_ENV).map(String::as_str),
            Some(API_KEY)
        );
        assert!(!env.contains_key("NODE_OPTIONS"));
        assert!(!env.contains_key("ELECTRON_RUN_AS_NODE"));
        assert!(harness.controller.is_active());
        assert_eq!(
            harness.controller.managed_origin().as_deref(),
            Some("http://127.0.0.1:7480")
        );
        assert_eq!(harness.controller.managed_session(), None);
        let mut settings = harness.store.settings_snapshot();
        settings.server_kind = Some(ServerKind::Local);
        harness.store.set_settings(settings);
        let session = harness.controller.managed_session().expect("session");
        assert_eq!(session.origin, "http://127.0.0.1:7480");
        assert_eq!(session.token, "poph_gt_token");
        let stopped = harness.controller.stop().await;
        assert_eq!(stopped.status, LocalServerStatus::Stopped);
        assert_eq!(entry.supervisor.stop_calls.load(Ordering::SeqCst), 1);
        assert!(!harness.controller.is_active());
        let restarted = harness.controller.restart().await;
        assert_eq!(restarted.status, LocalServerStatus::Running);
        assert_eq!(entry.supervisor.start_calls.load(Ordering::SeqCst), 2);
        assert_eq!(entry.supervisor.stop_calls.load(Ordering::SeqCst), 2);
        harness.controller.stop_for_quit().await;
        assert_eq!(
            entry.supervisor.stop_for_quit_calls.load(Ordering::SeqCst),
            1
        );
    });
}

#[test]
fn reuses_supervisor_while_configuration_is_unchanged_and_replaces_on_port_change() {
    let harness = create_harness("reuse-supervisor", |_| {});
    write_config(harness.paths(), 7480, false, "en-US");
    write_secrets(harness.paths(), Some("poph_gt_token"), None);
    let rt = runtime();
    rt.block_on(async {
        harness.controller.start().await;
        harness.controller.start().await;
        assert_eq!(harness.captured.lock().expect("captured").len(), 1);
        harness.controller.stop().await;
        write_config(harness.paths(), 7481, false, "en-US");
        harness.controller.start().await;
        let captured = harness.captured.lock().expect("captured").clone();
        assert_eq!(captured.len(), 2);
        assert_eq!(captured[1].options.port, 7481);
    });
}

#[test]
fn surfaces_supervisor_start_failure_as_a_failed_state() {
    let harness = create_harness("start-failure", |options| {
        options.create_supervisor = Some(Arc::new(|supervisor_options: SupervisorOptions| {
            let supervisor = Arc::new(FakeSupervisor::new(&supervisor_options));
            supervisor.set_start_error("spawn failed");
            supervisor as Arc<dyn SupervisorLike>
        }));
    });
    write_config(harness.paths(), 7480, false, "en-US");
    write_secrets(harness.paths(), Some("poph_gt_token"), None);
    let rt = runtime();
    let state = rt.block_on(harness.controller.start());
    assert_eq!(state.status, LocalServerStatus::Failed);
    assert_eq!(state.last_error.as_deref(), Some("spawn failed"));
}

#[test]
fn does_not_return_managed_session_for_remote_servers_or_missing_tokens() {
    let harness = create_harness("managed-session", |_| {});
    write_config(harness.paths(), 7480, false, "en-US");
    write_secrets(harness.paths(), Some("poph_gt_token"), None);
    let rt = runtime();
    rt.block_on(async {
        harness.controller.start().await;
        let mut settings = harness.store.settings_snapshot();
        settings.server_kind = Some(ServerKind::Remote);
        harness.store.set_settings(settings);
        assert_eq!(harness.controller.managed_session(), None);
        let mut settings = harness.store.settings_snapshot();
        settings.server_kind = Some(ServerKind::Local);
        harness.store.set_settings(settings);
        write_secrets(harness.paths(), None, None);
        assert_eq!(harness.controller.managed_session(), None);
        harness.controller.stop().await;
        write_secrets(harness.paths(), Some("poph_gt_token"), None);
        assert_eq!(harness.controller.managed_session(), None);
    });
}

#[test]
fn returns_stopped_when_stopping_before_supervisor_exists() {
    let harness = create_harness("stop-before", |_| {});
    let rt = runtime();
    rt.block_on(async {
        let state = harness.controller.stop().await;
        assert_eq!(state.status, LocalServerStatus::Stopped);
        harness.controller.stop_for_quit().await;
    });
}

#[test]
fn does_not_leak_token_or_llm_key_through_state_origins_or_settings() {
    let harness = create_harness("no-leak", |_| {});
    write_config(harness.paths(), 7480, false, "en-US");
    write_secrets(harness.paths(), Some("poph_gt_secret_value"), Some(API_KEY));
    let rt = runtime();
    rt.block_on(async {
        harness.controller.start().await;
        let surface = format!(
            "{:?}\n{:?}\n{:?}\n{:?}",
            harness.controller.get_state(),
            harness.controller.get_settings(),
            harness.controller.local_origin(),
            harness.controller.managed_session()
        );
        assert!(!surface.contains(API_KEY));
        assert!(!surface.contains("poph_gt_secret_value"));
        let json_surface = format!(
            "{}\n{}",
            serde_json::to_string(&harness.controller.get_state()).expect("state json"),
            serde_json::to_string(&harness.controller.get_settings()).expect("settings json")
        );
        assert!(!json_surface.contains(API_KEY));
        assert!(!json_surface.contains("poph_gt_secret_value"));
    });
}

#[test]
fn opens_data_and_logs_folders_creating_them_when_needed() {
    let opened: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let collected = opened.clone();
    let harness = create_harness("folders", move |options| {
        options.open_path = Some(Arc::new(move |folder: &str| {
            collected.lock().expect("opened").push(folder.to_string());
            Ok(())
        }));
    });
    fs::remove_dir_all(&harness.paths().data_dir).expect("remove data");
    fs::remove_dir_all(&harness.paths().logs_dir).expect("remove logs");
    let rt = runtime();
    rt.block_on(async {
        assert_eq!(
            harness.controller.open_folder(LocalFolderKind::Data).await,
            LocalOpenFolderResult::Ok
        );
        assert!(Path::new(&harness.paths().data_dir).exists());
        assert_eq!(
            harness.controller.open_folder(LocalFolderKind::Logs).await,
            LocalOpenFolderResult::Ok
        );
        assert!(Path::new(&harness.paths().logs_dir).exists());
    });
    assert_eq!(
        *opened.lock().expect("opened"),
        vec![
            harness.paths().data_dir.clone(),
            harness.paths().logs_dir.clone(),
        ]
    );
}

#[test]
fn reports_open_failed_when_opener_returns_error_or_throws() {
    let returned = create_harness("open-error", |options| {
        options.open_path = Some(Arc::new(|_| Err("no handler".to_string())));
    });
    let thrown = create_harness("open-throw", |options| {
        options.open_path = Some(Arc::new(|_| Err("boom".to_string())));
    });
    let rt = runtime();
    rt.block_on(async {
        assert_eq!(
            returned.controller.open_folder(LocalFolderKind::Data).await,
            LocalOpenFolderResult::OpenFailed
        );
        assert_eq!(
            thrown.controller.open_folder(LocalFolderKind::Logs).await,
            LocalOpenFolderResult::OpenFailed
        );
    });
}

type SeenHeaders = Arc<Mutex<Vec<(String, Vec<(String, String)>)>>>;

struct RecordingLlmClient {
    seen: SeenHeaders,
    calls: Arc<AtomicUsize>,
    response: Result<HttpResponse, HttpError>,
}

impl LlmHttpClient for RecordingLlmClient {
    fn get(
        &self,
        url: &str,
        headers: &[(String, String)],
        _timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.seen
            .lock()
            .expect("seen")
            .push((url.to_string(), headers.to_vec()));
        self.response.clone()
    }
}

fn llm_client(
    response: Result<HttpResponse, HttpError>,
) -> (Arc<RecordingLlmClient>, SeenHeaders, Arc<AtomicUsize>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let calls = Arc::new(AtomicUsize::new(0));
    let client = Arc::new(RecordingLlmClient {
        seen: seen.clone(),
        calls: calls.clone(),
        response,
    });
    (client, seen, calls)
}

#[test]
fn llm_probe_reports_elapsed_time_without_exposing_the_key() {
    let (client, seen, _) = llm_client(Ok(HttpResponse {
        status: 200,
        body: "{\"data\":[{\"id\":\"a\"},{\"id\":\"b\"}]}".to_string(),
    }));
    let harness = create_harness("llm-probe", move |options| {
        options.llm_http = Some(client as Arc<dyn LlmHttpClient>);
    });
    let rt = runtime();
    let result = rt.block_on(harness.controller.test_llm(&LocalLlmTestInput {
        url_base: " https://api.example.test/v1/ ".to_string(),
        model: "gpt-4.1-mini".to_string(),
        api_key: Some(API_KEY.to_string()),
    }));
    let LocalLlmTestResult::Ok {
        status,
        model_count,
        ms,
    } = result
    else {
        panic!("expected ok");
    };
    assert_eq!(status, 200);
    assert_eq!(model_count, Some(2));
    assert!(ms < 60_000);
    let seen = seen.lock().expect("seen").clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].0, "https://api.example.test/v1/models");
    let headers = &seen[0].1;
    assert!(headers.iter().any(|(name, value)| name == "Authorization"
        && value.as_str() == format!("Bearer {API_KEY}").as_str()));
    assert!(
        headers
            .iter()
            .any(|(name, value)| name == "Accept" && value == "application/json")
    );
    let serialized = serde_json::to_string(&LocalLlmTestResult::Ok {
        status,
        model_count,
        ms,
    })
    .expect("serialize");
    assert!(!serialized.contains(API_KEY));
}

#[test]
fn llm_probe_omits_authorization_when_key_is_empty() {
    let (client, seen, _) = llm_client(Ok(HttpResponse {
        status: 200,
        body: "{}".to_string(),
    }));
    let harness = create_harness("llm-no-key", move |options| {
        options.llm_http = Some(client as Arc<dyn LlmHttpClient>);
    });
    let rt = runtime();
    let result = rt.block_on(harness.controller.test_llm(&LocalLlmTestInput {
        url_base: "http://127.0.0.1:7480/v1".to_string(),
        model: "model-a".to_string(),
        api_key: Some("   ".to_string()),
    }));
    let LocalLlmTestResult::Ok { model_count, .. } = result else {
        panic!("expected ok");
    };
    assert_eq!(model_count, None);
    let seen = seen.lock().expect("seen").clone();
    assert!(!seen[0].1.iter().any(|(name, _)| name == "Authorization"));
}

#[test]
fn llm_probe_returns_typed_failures_without_leaking_the_key() {
    let (http_client, _, _) = llm_client(Ok(HttpResponse {
        status: 401,
        body: "denied".to_string(),
    }));
    let http_harness = create_harness("llm-http", move |options| {
        options.llm_http = Some(http_client as Arc<dyn LlmHttpClient>);
    });
    let (unreachable_client, _, _) = llm_client(Err(HttpError::new(
        HttpErrorKind::Unreachable,
        &format!("connect failed for {API_KEY}"),
    )));
    let unreachable_harness = create_harness("llm-unreachable", move |options| {
        options.llm_http = Some(unreachable_client as Arc<dyn LlmHttpClient>);
    });
    let rt = runtime();
    let rejected = rt.block_on(http_harness.controller.test_llm(&LocalLlmTestInput {
        url_base: "https://api.example.test/v1".to_string(),
        model: "model-a".to_string(),
        api_key: Some(API_KEY.to_string()),
    }));
    assert_eq!(
        rejected,
        LocalLlmTestResult::Err {
            code: poph_desktop_tauri_core::local::llm_test::LlmConnectionErrorCode::HttpError,
            status: Some(401),
        }
    );
    assert!(
        !serde_json::to_string(&rejected)
            .expect("json")
            .contains(API_KEY)
    );
    let failed = rt.block_on(unreachable_harness.controller.test_llm(&LocalLlmTestInput {
        url_base: "https://api.example.test/v1".to_string(),
        model: "model-a".to_string(),
        api_key: Some(API_KEY.to_string()),
    }));
    assert_eq!(
        failed,
        LocalLlmTestResult::Err {
            code: poph_desktop_tauri_core::local::llm_test::LlmConnectionErrorCode::Unreachable,
            status: None,
        }
    );
    assert!(
        !serde_json::to_string(&failed)
            .expect("json")
            .contains(API_KEY)
    );
}

#[test]
fn llm_probe_rejects_malformed_provider_addresses_before_fetching() {
    let (client, _, calls) = llm_client(Ok(HttpResponse {
        status: 200,
        body: "{}".to_string(),
    }));
    let harness = create_harness("llm-invalid", move |options| {
        options.llm_http = Some(client as Arc<dyn LlmHttpClient>);
    });
    let rt = runtime();
    for url_base in [
        "",
        "not-a-url",
        "ftp://host/v1",
        "https://user:pass@host/v1",
    ] {
        let result = rt.block_on(harness.controller.test_llm(&LocalLlmTestInput {
            url_base: url_base.to_string(),
            model: "model-a".to_string(),
            api_key: None,
        }));
        assert_eq!(
            result,
            LocalLlmTestResult::Err {
                code: poph_desktop_tauri_core::local::llm_test::LlmConnectionErrorCode::InvalidUrl,
                status: None,
            },
            "{url_base}"
        );
    }
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn serializes_bridge_results_with_electron_shapes() {
    let settings = LocalSettingsSetResult::Ok {
        settings: poph_desktop_tauri_core::local::controller::LocalSettingsSnapshot {
            start_at_login: true,
            keep_running: false,
            setup: poph_desktop_tauri_core::local::controller::LocalSetupInput {
                organization_name: None,
                department_name: None,
                default_locale: None,
                llm_url_base: None,
                llm_model: None,
                install_model: true,
                has_llm_key: false,
            },
        },
    };
    assert_eq!(
        serde_json::to_value(&settings).expect("json"),
        json!({
            "ok": true,
            "settings": {
                "startAtLogin": true,
                "keepRunning": false,
                "setup": {
                    "organizationName": null,
                    "departmentName": null,
                    "defaultLocale": null,
                    "llmUrlBase": null,
                    "llmModel": null,
                    "installModel": true,
                    "hasLlmKey": false,
                },
            },
        })
    );
    assert_eq!(
        serde_json::to_value(LocalSettingsSetResult::Err {
            code: LocalSettingsErrorCode::InvalidSettings,
        })
        .expect("json"),
        json!({"ok": false, "code": "invalid_settings"})
    );
    assert_eq!(
        serde_json::to_value(LocalTokenResult::Ok {
            token: "poph_gt_x".to_string(),
        })
        .expect("json"),
        json!({"ok": true, "token": "poph_gt_x"})
    );
    assert_eq!(
        serde_json::to_value(LocalOpenFolderResult::OpenFailed).expect("json"),
        json!({"ok": false, "code": "open_failed"})
    );
    assert_eq!(
        serde_json::to_value(LocalLlmTestResult::Ok {
            status: 200,
            model_count: None,
            ms: 5,
        })
        .expect("json"),
        json!({"ok": true, "status": 200, "modelCount": null, "ms": 5})
    );
    assert_eq!(
        serde_json::to_value(LocalLlmTestResult::Err {
            code: poph_desktop_tauri_core::local::llm_test::LlmConnectionErrorCode::HttpError,
            status: Some(401),
        })
        .expect("json"),
        json!({"ok": false, "code": "http_error", "status": 401})
    );
    assert_eq!(
        serde_json::to_value(LocalLlmTestResult::Err {
            code: poph_desktop_tauri_core::local::llm_test::LlmConnectionErrorCode::Timeout,
            status: None,
        })
        .expect("json"),
        json!({"ok": false, "code": "timeout"})
    );
}
