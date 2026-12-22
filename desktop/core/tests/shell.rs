use async_trait::async_trait;
use poph_desktop_tauri_core::guards::GuardContext;
use poph_desktop_tauri_core::local::types::{LocalServerState, LocalServerStatus};
use poph_desktop_tauri_core::locale::Locale;
use poph_desktop_tauri_core::probe::{ProbeErrorCode, ProbeResult, ProbeSuccess};
use poph_desktop_tauri_core::product::{ProductProfile, ProductServerConfig};
use poph_desktop_tauri_core::settings::{ServerKind, Settings, empty_settings};
use poph_desktop_tauri_core::shell::{
    AppPage, CancelAction, LocalServerPort, ProbePort, REMOTE_LOAD_FINISHED_GRACE_MS,
    REMOTE_LOAD_TIMEOUT_MS, RetryResult, SaveServerErrorCode, SaveServerResult, ServerChoice,
    ShellController, ShellMode, ShellOptions, ShellSettings, ShellSurface, initial_server_origin,
    offline_retry_interval_ms, remote_load_failed,
};
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

fn prompt_profile() -> ProductProfile {
    ProductProfile {
        schema: 1,
        id: "pop-harness".to_string(),
        app_id: "io.github.vallewillian-source.popharness".to_string(),
        product_name: "POP Harness".to_string(),
        executable_name: "pop-harness".to_string(),
        description: "POP Harness Console desktop app".to_string(),
        linux_category: "Network".to_string(),
        server: ProductServerConfig::Prompt { local: None },
    }
}

fn local_profile() -> ProductProfile {
    ProductProfile {
        server: ProductServerConfig::Prompt { local: Some(true) },
        ..prompt_profile()
    }
}

fn fixed_profile() -> ProductProfile {
    ProductProfile {
        id: "desktop-test".to_string(),
        app_id: "com.example.desktop-test".to_string(),
        product_name: "Desktop Test".to_string(),
        executable_name: "desktop-test".to_string(),
        server: ProductServerConfig::Fixed {
            url: "http://127.0.0.1:43123".to_string(),
        },
        ..prompt_profile()
    }
}

struct StoreState {
    settings: Settings,
    fail_on_load: bool,
    fail_on_write: bool,
    writes: Vec<Option<String>>,
}

struct FakeStore {
    state: Mutex<StoreState>,
}

impl FakeStore {
    fn new(settings: Settings) -> Self {
        Self {
            state: Mutex::new(StoreState {
                settings,
                fail_on_load: false,
                fail_on_write: false,
                writes: Vec::new(),
            }),
        }
    }

    fn set_fail_on_load(&self, value: bool) {
        self.state.lock().unwrap().fail_on_load = value;
    }

    fn set_fail_on_write(&self, value: bool) {
        self.state.lock().unwrap().fail_on_write = value;
    }

    fn settings(&self) -> Settings {
        self.state.lock().unwrap().settings.clone()
    }

    fn writes(&self) -> Vec<Option<String>> {
        self.state.lock().unwrap().writes.clone()
    }
}

impl ShellSettings for FakeStore {
    fn load(&self) -> Result<Settings, String> {
        let state = self.state.lock().unwrap();
        if state.fail_on_load {
            return Err("load failed".to_string());
        }
        Ok(state.settings.clone())
    }

    fn set_server(&self, server: Option<&str>) -> Result<Settings, String> {
        let mut state = self.state.lock().unwrap();
        if state.fail_on_write {
            return Err("write failed".to_string());
        }
        let value = server.map(|value| value.to_string());
        state.writes.push(value.clone());
        state.settings.server = value.clone();
        state.settings.server_kind = if value.is_some() {
            Some(ServerKind::Remote)
        } else {
            None
        };
        Ok(state.settings.clone())
    }

    fn set_server_kind(&self, server_kind: Option<ServerKind>) -> Result<Settings, String> {
        let mut state = self.state.lock().unwrap();
        if state.fail_on_write {
            return Err("write failed".to_string());
        }
        match server_kind {
            Some(ServerKind::Local) => {
                state.settings.server = None;
                state.settings.server_kind = Some(ServerKind::Local);
            }
            Some(ServerKind::Remote) if state.settings.server.is_some() => {
                state.settings.server_kind = Some(ServerKind::Remote);
            }
            _ => {
                state.settings.server = None;
                state.settings.server_kind = None;
            }
        }
        Ok(state.settings.clone())
    }
}

struct SurfaceState {
    events: Vec<String>,
    guard_context: Option<GuardContext>,
}

struct FakeSurface {
    state: Mutex<SurfaceState>,
    visible: AtomicBool,
    minimized: AtomicBool,
    destroyed: AtomicBool,
}

impl FakeSurface {
    fn new() -> Self {
        Self {
            state: Mutex::new(SurfaceState {
                events: Vec::new(),
                guard_context: None,
            }),
            visible: AtomicBool::new(true),
            minimized: AtomicBool::new(false),
            destroyed: AtomicBool::new(false),
        }
    }

    fn events(&self) -> Vec<String> {
        self.state.lock().unwrap().events.clone()
    }

    fn clear_events(&self) {
        self.state.lock().unwrap().events.clear();
    }

    fn guard_context(&self) -> Option<GuardContext> {
        self.state.lock().unwrap().guard_context.clone()
    }
}

impl ShellSurface for FakeSurface {
    fn set_guard_context(&self, context: &GuardContext) {
        self.state.lock().unwrap().guard_context = Some(context.clone());
    }

    fn load_local(&self, page: AppPage) {
        let name = match page {
            AppPage::Connect => "connect",
            AppPage::Offline => "offline",
            AppPage::Setup => "setup",
            AppPage::LocalServer => "localServer",
        };
        self.state
            .lock()
            .unwrap()
            .events
            .push(format!("local:{name}"));
    }

    fn load_remote(&self, url: &str) {
        self.state
            .lock()
            .unwrap()
            .events
            .push(format!("remote:{url}"));
    }

    fn is_visible(&self) -> bool {
        self.visible.load(Ordering::SeqCst)
    }

    fn is_minimized(&self) -> bool {
        self.minimized.load(Ordering::SeqCst)
    }

    fn is_destroyed(&self) -> bool {
        self.destroyed.load(Ordering::SeqCst)
    }
}

fn probe_ok(login_url: &str) -> ProbeResult {
    ProbeResult::Ok(ProbeSuccess {
        product_name: "POP Harness".to_string(),
        login_url: login_url.to_string(),
    })
}

fn probe_fail(code: ProbeErrorCode) -> ProbeResult {
    ProbeResult::Err(code)
}

struct ImmediateProbe {
    calls: Mutex<Vec<String>>,
    results: Mutex<VecDeque<ProbeResult>>,
}

impl ImmediateProbe {
    fn new(results: Vec<ProbeResult>) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            results: Mutex::new(results.into()),
        }
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl ProbePort for ImmediateProbe {
    async fn probe(&self, origin: &str) -> ProbeResult {
        self.calls.lock().unwrap().push(origin.to_string());
        let next = self.results.lock().unwrap().pop_front();
        next.unwrap_or_else(|| probe_ok(""))
    }
}

type ProbeRequest = (String, oneshot::Sender<ProbeResult>);
type ControlProbeParts = (
    Arc<ControlProbe>,
    Arc<Mutex<Vec<String>>>,
    mpsc::UnboundedReceiver<ProbeRequest>,
);

struct ControlProbe {
    calls: Arc<Mutex<Vec<String>>>,
    requests: mpsc::UnboundedSender<ProbeRequest>,
}

#[async_trait]
impl ProbePort for ControlProbe {
    async fn probe(&self, origin: &str) -> ProbeResult {
        self.calls.lock().unwrap().push(origin.to_string());
        let (sender, receiver) = oneshot::channel();
        let _ = self.requests.send((origin.to_string(), sender));
        receiver
            .await
            .unwrap_or_else(|_| probe_fail(ProbeErrorCode::Unreachable))
    }
}

fn control_probe() -> ControlProbeParts {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let (sender, receiver) = mpsc::unbounded_channel();
    (
        Arc::new(ControlProbe {
            calls: calls.clone(),
            requests: sender,
        }),
        calls,
        receiver,
    )
}

type ProbeFuture = Pin<Box<dyn Future<Output = ProbeResult> + Send>>;

struct FnProbe {
    calls: Arc<Mutex<Vec<String>>>,
    handler: Box<dyn Fn(String) -> ProbeFuture + Send + Sync>,
}

#[async_trait]
impl ProbePort for FnProbe {
    async fn probe(&self, origin: &str) -> ProbeResult {
        self.calls.lock().unwrap().push(origin.to_string());
        (self.handler)(origin.to_string()).await
    }
}

struct FakeLocal {
    configured: AtomicBool,
    active: AtomicBool,
    origin: Mutex<Option<String>>,
    start_calls: AtomicUsize,
    stop_calls: AtomicUsize,
    start_status: Mutex<LocalServerStatus>,
    start_port: Mutex<Option<u32>>,
}

impl FakeLocal {
    fn new() -> Self {
        Self {
            configured: AtomicBool::new(true),
            active: AtomicBool::new(false),
            origin: Mutex::new(Some("http://127.0.0.1:7480".to_string())),
            start_calls: AtomicUsize::new(0),
            stop_calls: AtomicUsize::new(0),
            start_status: Mutex::new(LocalServerStatus::Running),
            start_port: Mutex::new(Some(7480)),
        }
    }

    fn set_configured(&self, value: bool) {
        self.configured.store(value, Ordering::SeqCst);
    }

    fn set_origin(&self, value: Option<&str>) {
        *self.origin.lock().unwrap() = value.map(|value| value.to_string());
    }

    fn set_start_status(&self, status: LocalServerStatus) {
        *self.start_status.lock().unwrap() = status;
    }

    fn set_start_port(&self, port: Option<u32>) {
        *self.start_port.lock().unwrap() = port;
    }

    fn start_calls(&self) -> usize {
        self.start_calls.load(Ordering::SeqCst)
    }

    fn stop_calls(&self) -> usize {
        self.stop_calls.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl LocalServerPort for FakeLocal {
    fn configured(&self) -> bool {
        self.configured.load(Ordering::SeqCst)
    }

    fn is_active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }

    fn local_origin(&self) -> Option<String> {
        self.origin.lock().unwrap().clone()
    }

    async fn start(&self) -> Result<LocalServerState, String> {
        self.start_calls.fetch_add(1, Ordering::SeqCst);
        let status = *self.start_status.lock().unwrap();
        self.active
            .store(status == LocalServerStatus::Running, Ordering::SeqCst);
        Ok(LocalServerState {
            status,
            port: *self.start_port.lock().unwrap(),
            version: Some("0.3.0".to_string()),
            last_error: if status == LocalServerStatus::Failed {
                Some("port in use".to_string())
            } else {
                None
            },
            updated_at: None,
            completed_steps: Vec::new(),
        })
    }

    async fn stop(&self) -> Result<LocalServerState, String> {
        self.stop_calls.fetch_add(1, Ordering::SeqCst);
        self.active.store(false, Ordering::SeqCst);
        Ok(LocalServerState::empty())
    }
}

struct Harness {
    controller: Arc<ShellController>,
    store: Arc<FakeStore>,
    surface: Arc<FakeSurface>,
}

fn settings_for(saved_server: Option<&str>, server_kind: Option<ServerKind>) -> Settings {
    let mut settings = empty_settings();
    settings.server = saved_server.map(|value| value.to_string());
    settings.server_kind = server_kind.or_else(|| {
        if saved_server.is_some() {
            Some(ServerKind::Remote)
        } else {
            None
        }
    });
    settings
}

fn setup_probe(
    profile: ProductProfile,
    saved_server: Option<&str>,
    server_kind: Option<ServerKind>,
    local: Option<Arc<FakeLocal>>,
    probe: Arc<dyn ProbePort>,
) -> Harness {
    let store = Arc::new(FakeStore::new(settings_for(saved_server, server_kind)));
    let surface = Arc::new(FakeSurface::new());
    let controller = Arc::new(ShellController::new(
        ShellOptions {
            profile,
            logo_data_url: Some("data:image/png;base64,AAAA".to_string()),
            locale: Locale::PtBr,
            app_origin: Some("app://local".to_string()),
            local: local.clone().map(|value| value as Arc<dyn LocalServerPort>),
        },
        store.clone(),
        surface.clone(),
        probe,
    ));
    Harness {
        controller,
        store,
        surface,
    }
}

fn setup(
    profile: ProductProfile,
    saved_server: Option<&str>,
    local: Option<Arc<FakeLocal>>,
) -> Harness {
    setup_probe(
        profile,
        saved_server,
        None,
        local,
        Arc::new(ImmediateProbe::new(Vec::new())),
    )
}

fn setup_local_kind(local: Arc<FakeLocal>) -> Harness {
    setup_probe(
        local_profile(),
        None,
        Some(ServerKind::Local),
        Some(local),
        Arc::new(ImmediateProbe::new(Vec::new())),
    )
}

const SERVER: &str = "http://127.0.0.1:43123";
const MANAGED: &str = "http://127.0.0.1:7480";
const MANAGED_LOGIN: &str = "https://auth.example.com/login";

#[tokio::test]
async fn shows_the_connect_page_on_first_run_with_no_saved_server() {
    let h = setup(prompt_profile(), None, None);
    h.controller.start().await;
    assert_eq!(h.surface.events(), vec!["local:connect"]);
    assert_eq!(h.controller.mode().await, ShellMode::Connect);
    let state = h.controller.server_state().await;
    assert_eq!(state.profile, prompt_profile());
    assert_eq!(state.server, None);
    assert!(!state.can_cancel);
    assert_eq!(state.locale, Locale::PtBr);
    assert_eq!(
        state.logo_data_url.as_deref(),
        Some("data:image/png;base64,AAAA")
    );
    assert!(!state.local.enabled);
    assert_eq!(state.local.server_kind, None);
    assert_eq!(state.local.origin, None);
    assert_eq!(h.controller.locale_value(), Locale::PtBr);
    let context = h.controller.guard_context().await;
    assert_eq!(context.server_origin, None);
    assert_eq!(context.login_origin, None);
    assert_eq!(context.app_origin, "app://local");
    assert_eq!(h.surface.guard_context(), Some(context));
    assert_eq!(h.store.settings().server, None);
}

#[tokio::test]
async fn probes_a_saved_server_and_opens_the_console_on_success() {
    let probe = Arc::new(ImmediateProbe::new(vec![probe_ok(
        "https://auth.example.com/login?return=x",
    )]));
    let h = setup_probe(prompt_profile(), Some(SERVER), None, None, probe.clone());
    h.controller.start().await;
    assert_eq!(probe.calls(), vec![SERVER.to_string()]);
    assert_eq!(h.surface.events(), vec![format!("remote:{SERVER}")]);
    assert_eq!(h.controller.mode().await, ShellMode::Remote);
    let state = h.controller.server_state().await;
    assert_eq!(state.server.as_deref(), Some(SERVER));
    assert!(!state.can_cancel);
    let context = h.controller.guard_context().await;
    assert_eq!(context.server_origin.as_deref(), Some(SERVER));
    assert_eq!(
        context.login_origin.as_deref(),
        Some("https://auth.example.com")
    );
    assert_eq!(context.app_origin, "app://local");
    assert_eq!(h.store.writes(), Vec::<Option<String>>::new());
}

#[tokio::test]
async fn server_state_waits_for_the_startup_probe_to_finish() {
    let (probe, _calls, mut rx) = control_probe();
    let h = setup_probe(fixed_profile(), None, None, None, probe);
    let controller = h.controller.clone();
    let starting = tokio::spawn(async move { controller.start().await });
    let (origin, respond) = rx.recv().await.expect("startup probe");
    assert_eq!(origin, "http://127.0.0.1:43123");
    let controller = h.controller.clone();
    let mut waiting = tokio::spawn(async move { controller.server_state().await });
    assert!(
        tokio::time::timeout(Duration::from_millis(50), &mut waiting)
            .await
            .is_err(),
        "server_state must stay pending while the shell is starting"
    );
    respond.send(probe_ok("")).expect("probe response");
    starting.await.expect("start task");
    let state = waiting.await.expect("server state task");
    assert_eq!(state.server.as_deref(), Some("http://127.0.0.1:43123"));
    assert!(!state.can_cancel);
    assert_eq!(h.controller.mode().await, ShellMode::Remote);
}

#[tokio::test]
async fn opens_the_offline_page_and_retries_every_ten_seconds_while_visible() {
    let probe = Arc::new(ImmediateProbe::new(vec![
        probe_fail(ProbeErrorCode::Timeout),
        probe_fail(ProbeErrorCode::Timeout),
    ]));
    let h = setup_probe(prompt_profile(), Some(SERVER), None, None, probe.clone());
    h.controller.start().await;
    assert_eq!(h.surface.events(), vec!["local:offline"]);
    assert_eq!(h.controller.mode().await, ShellMode::Offline);
    assert!(h.controller.offline_timer_active().await);
    assert_eq!(offline_retry_interval_ms(), 10_000);

    h.controller.auto_retry().await;
    assert_eq!(probe.calls().len(), 2);
    assert_eq!(h.controller.mode().await, ShellMode::Offline);
    assert!(h.controller.offline_timer_active().await);

    h.surface.visible.store(false, Ordering::SeqCst);
    h.controller.auto_retry().await;
    assert_eq!(probe.calls().len(), 2);
    h.surface.visible.store(true, Ordering::SeqCst);
    h.surface.minimized.store(true, Ordering::SeqCst);
    h.controller.auto_retry().await;
    assert_eq!(probe.calls().len(), 2);
    h.surface.minimized.store(false, Ordering::SeqCst);
    h.surface.destroyed.store(true, Ordering::SeqCst);
    h.controller.auto_retry().await;
    assert_eq!(probe.calls().len(), 2);
    h.surface.destroyed.store(false, Ordering::SeqCst);

    h.controller.auto_retry().await;
    assert_eq!(probe.calls().len(), 3);
    assert_eq!(
        h.surface.events(),
        vec!["local:offline".to_string(), format!("remote:{SERVER}")]
    );
    assert_eq!(h.controller.mode().await, ShellMode::Remote);
    assert!(!h.controller.offline_timer_active().await);
}

#[tokio::test]
async fn handles_manual_retry_from_the_offline_page() {
    let probe = Arc::new(ImmediateProbe::new(vec![
        probe_fail(ProbeErrorCode::Unreachable),
        probe_fail(ProbeErrorCode::Unreachable),
        probe_ok(""),
    ]));
    let h = setup_probe(prompt_profile(), Some(SERVER), None, None, probe);
    h.controller.start().await;
    assert_eq!(
        h.controller.retry().await,
        RetryResult::Err(ProbeErrorCode::Unreachable)
    );
    assert_eq!(h.controller.mode().await, ShellMode::Offline);
    assert_eq!(h.controller.retry().await, RetryResult::Ok);
    assert_eq!(h.controller.mode().await, ShellMode::Remote);
    assert_eq!(
        h.surface.events().last().map(String::as_str),
        Some(format!("remote:{SERVER}").as_str())
    );
    assert!(!h.controller.offline_timer_active().await);
    assert_eq!(
        h.controller.retry().await,
        RetryResult::Err(ProbeErrorCode::InvalidAddress)
    );
}

#[tokio::test]
async fn returns_to_offline_on_did_fail_load_of_the_main_frame_except_when_aborted() {
    let h = setup(prompt_profile(), Some(SERVER), None);
    h.controller.start().await;
    h.controller.handle_remote_fail_load(-105, false).await;
    assert_eq!(h.controller.mode().await, ShellMode::Remote);
    h.controller.handle_remote_fail_load(-3, true).await;
    assert_eq!(h.controller.mode().await, ShellMode::Remote);
    h.controller.handle_remote_fail_load(-105, true).await;
    assert_eq!(h.controller.mode().await, ShellMode::Offline);
    assert_eq!(
        h.surface.events(),
        vec![format!("remote:{SERVER}"), "local:offline".to_string()]
    );
    assert!(h.controller.offline_timer_active().await);
}

#[tokio::test]
async fn normalizes_and_probes_input_in_test_server_and_rejects_invalid_input() {
    let probe = Arc::new(ImmediateProbe::new(vec![probe_ok(
        "https://auth.example.com/login",
    )]));
    let h = setup_probe(prompt_profile(), None, None, None, probe.clone());
    assert_eq!(
        h.controller.test_server("ftp://example.com").await,
        ProbeResult::Err(ProbeErrorCode::InvalidAddress)
    );
    assert!(probe.calls().is_empty());
    assert_eq!(
        h.controller.test_server("127.0.0.1:43123/").await,
        probe_ok("https://auth.example.com/login")
    );
    assert_eq!(probe.calls(), vec![SERVER.to_string()]);
}

#[tokio::test]
async fn saves_the_server_atomically_before_loading_the_console() {
    let h = setup(prompt_profile(), None, None);
    h.controller.start().await;
    assert_eq!(h.controller.test_server(SERVER).await, probe_ok(""));
    assert_eq!(
        h.controller
            .save_server("http://127.0.0.1:43123/path")
            .await,
        SaveServerResult::Err(SaveServerErrorCode::InvalidAddress)
    );
    assert_eq!(
        h.controller.save_server("ftp://127.0.0.1").await,
        SaveServerResult::Err(SaveServerErrorCode::InvalidAddress)
    );
    assert!(h.store.writes().is_empty());
    assert_eq!(
        h.controller.save_server(SERVER).await,
        SaveServerResult::Ok {
            origin: SERVER.to_string()
        }
    );
    assert_eq!(h.store.writes(), vec![Some(SERVER.to_string())]);
    assert_eq!(
        h.surface.events(),
        vec!["local:connect".to_string(), format!("remote:{SERVER}")]
    );
    assert_eq!(h.controller.mode().await, ShellMode::Remote);
    let state = h.controller.server_state().await;
    assert_eq!(state.server.as_deref(), Some(SERVER));
    assert!(!state.can_cancel);
    assert_eq!(h.store.settings().server.as_deref(), Some(SERVER));
    assert_eq!(
        h.controller.guard_context().await.server_origin.as_deref(),
        Some(SERVER)
    );
}

#[tokio::test]
async fn returns_write_failed_without_loading_the_console_when_settings_cannot_be_written() {
    let h = setup(prompt_profile(), None, None);
    h.controller.start().await;
    let _ = h.controller.test_server(SERVER).await;
    h.store.set_fail_on_write(true);
    h.surface.clear_events();
    assert_eq!(
        h.controller.save_server(SERVER).await,
        SaveServerResult::Err(SaveServerErrorCode::WriteFailed)
    );
    assert!(h.surface.events().is_empty());
    assert_eq!(h.controller.mode().await, ShellMode::Connect);
    h.store.set_fail_on_write(false);
    assert_eq!(
        h.controller.save_server(SERVER).await,
        SaveServerResult::Ok {
            origin: SERVER.to_string()
        }
    );
}

#[tokio::test]
async fn keeps_the_login_url_origin_scoped_to_the_server_it_came_from() {
    let other = "https://other.example.com";
    let server_owned = SERVER.to_string();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let probe = Arc::new(FnProbe {
        calls: calls.clone(),
        handler: Box::new(move |origin: String| {
            let result = if origin == server_owned {
                probe_ok("https://auth.example.com/login")
            } else {
                probe_ok("")
            };
            Box::pin(async move { result })
        }),
    });
    let h = setup_probe(prompt_profile(), None, None, None, probe);
    h.controller.start().await;
    let _ = h.controller.test_server(SERVER).await;
    assert_eq!(
        h.controller.save_server(SERVER).await,
        SaveServerResult::Ok {
            origin: SERVER.to_string()
        }
    );
    assert_eq!(*calls.lock().unwrap(), vec![SERVER.to_string()]);
    let context = h.controller.guard_context().await;
    assert_eq!(context.server_origin.as_deref(), Some(SERVER));
    assert_eq!(
        context.login_origin.as_deref(),
        Some("https://auth.example.com")
    );
    h.controller.cancel(Some(CancelAction::ChangeServer)).await;
    assert_eq!(h.controller.test_server(other).await, probe_ok(""));
    assert_eq!(
        h.controller.save_server(other).await,
        SaveServerResult::Ok {
            origin: other.to_string()
        }
    );
    assert_eq!(
        h.surface.events().last().map(String::as_str),
        Some(format!("remote:{other}").as_str())
    );
    let context = h.controller.guard_context().await;
    assert_eq!(context.server_origin.as_deref(), Some(other));
    assert_eq!(context.login_origin, None);
}

#[tokio::test]
async fn opens_the_connect_page_from_the_menu_prefills_state_and_returns_on_cancel() {
    let h = setup(prompt_profile(), Some(SERVER), None);
    h.controller.start().await;
    h.controller.open_connect_from_menu().await;
    assert_eq!(
        h.surface.events().last().map(String::as_str),
        Some("local:connect")
    );
    assert_eq!(h.controller.mode().await, ShellMode::Connect);
    let state = h.controller.server_state().await;
    assert_eq!(state.server.as_deref(), Some(SERVER));
    assert!(state.can_cancel);
    h.controller.open_connect_from_menu().await;
    assert_eq!(
        h.surface
            .events()
            .iter()
            .filter(|event| event.as_str() == "local:connect")
            .count(),
        1
    );
    h.controller.cancel(Some(CancelAction::Back)).await;
    assert_eq!(h.controller.mode().await, ShellMode::Remote);
    assert_eq!(
        h.surface.events().last().map(String::as_str),
        Some(format!("remote:{SERVER}").as_str())
    );
    assert!(!h.controller.server_state().await.can_cancel);
}

#[tokio::test]
async fn handles_cancel_change_server_from_the_console_and_from_offline() {
    let probe = Arc::new(ImmediateProbe::new(vec![
        probe_ok(""),
        probe_fail(ProbeErrorCode::Unreachable),
    ]));
    let h = setup_probe(prompt_profile(), Some(SERVER), None, None, probe);
    h.controller.start().await;
    h.controller.cancel(Some(CancelAction::ChangeServer)).await;
    assert_eq!(h.controller.mode().await, ShellMode::Connect);
    assert!(h.controller.server_state().await.can_cancel);
    h.controller.cancel(None).await;
    assert_eq!(h.controller.mode().await, ShellMode::Remote);
    assert!(!h.controller.server_state().await.can_cancel);

    h.controller.handle_remote_fail_load(-105, true).await;
    assert_eq!(h.controller.mode().await, ShellMode::Offline);
    assert!(h.controller.offline_timer_active().await);
    h.controller.cancel(Some(CancelAction::ChangeServer)).await;
    assert_eq!(h.controller.mode().await, ShellMode::Connect);
    assert!(h.controller.server_state().await.can_cancel);
    assert!(!h.controller.offline_timer_active().await);
    h.controller.cancel(Some(CancelAction::Back)).await;
    assert_eq!(h.controller.mode().await, ShellMode::Offline);
    assert_eq!(
        h.surface.events().last().map(String::as_str),
        Some("local:offline")
    );
    assert!(h.controller.offline_timer_active().await);
}

#[tokio::test]
async fn ignores_cancel_on_a_first_run_connect_page_and_change_server_without_a_saved_server() {
    let h = setup(prompt_profile(), None, None);
    h.controller.start().await;
    h.controller.cancel(Some(CancelAction::Back)).await;
    h.controller.cancel(Some(CancelAction::ChangeServer)).await;
    h.controller.cancel(None).await;
    assert_eq!(h.controller.mode().await, ShellMode::Connect);
    assert_eq!(h.surface.events(), vec!["local:connect"]);
    assert!(!h.controller.server_state().await.can_cancel);
}

#[tokio::test]
async fn keeps_the_offline_screen_while_the_window_is_recreated_and_resumes() {
    let probe = Arc::new(ImmediateProbe::new(vec![
        probe_fail(ProbeErrorCode::Unreachable),
        probe_ok(""),
    ]));
    let h = setup_probe(prompt_profile(), Some(SERVER), None, None, probe);
    h.controller.start().await;
    assert_eq!(h.controller.mode().await, ShellMode::Offline);
    h.controller.resume().await;
    assert_eq!(
        h.surface.events().last().map(String::as_str),
        Some("local:offline")
    );
    assert!(h.controller.offline_timer_active().await);
    assert_eq!(h.controller.retry().await, RetryResult::Ok);
    h.controller.resume().await;
    assert_eq!(h.controller.mode().await, ShellMode::Remote);
    assert_eq!(
        h.surface.events().last().map(String::as_str),
        Some(format!("remote:{SERVER}").as_str())
    );
}

#[tokio::test]
async fn treats_an_unreadable_settings_load_as_empty() {
    let h = setup(prompt_profile(), Some(SERVER), None);
    h.store.set_fail_on_load(true);
    h.controller.start().await;
    assert_eq!(h.controller.mode().await, ShellMode::Connect);
    assert_eq!(h.controller.server_state().await.server, None);
}

#[tokio::test]
async fn rejects_save_server_outside_connect_mode_while_the_startup_probe_is_pending() {
    let (probe, calls, mut rx) = control_probe();
    let h = setup_probe(prompt_profile(), Some(SERVER), None, None, probe);
    let controller = h.controller.clone();
    let starting = tokio::spawn(async move { controller.start().await });
    let (origin, respond) = rx.recv().await.expect("probe request");
    assert_eq!(origin, SERVER);
    assert_eq!(
        h.controller.save_server(SERVER).await,
        SaveServerResult::Err(SaveServerErrorCode::InvalidAddress)
    );
    assert!(h.store.writes().is_empty());
    let _ = respond.send(probe_ok(""));
    starting.await.expect("start task");
    assert_eq!(h.controller.mode().await, ShellMode::Remote);
    assert_eq!(h.surface.events(), vec![format!("remote:{SERVER}")]);
    assert_eq!(
        h.controller.save_server(SERVER).await,
        SaveServerResult::Err(SaveServerErrorCode::InvalidAddress)
    );
    assert_eq!(*calls.lock().unwrap(), vec![SERVER.to_string()]);
}

#[tokio::test]
async fn rejects_save_server_without_a_fresh_successful_probe_in_connect_mode() {
    let probe = Arc::new(ImmediateProbe::new(vec![
        probe_fail(ProbeErrorCode::Unreachable),
        probe_ok(""),
        probe_fail(ProbeErrorCode::Timeout),
    ]));
    let h = setup_probe(prompt_profile(), None, None, None, probe);
    h.controller.start().await;
    assert_eq!(
        h.controller.save_server(SERVER).await,
        SaveServerResult::Err(SaveServerErrorCode::InvalidAddress)
    );
    assert_eq!(
        h.controller.test_server(SERVER).await,
        probe_fail(ProbeErrorCode::Unreachable)
    );
    assert_eq!(
        h.controller.save_server(SERVER).await,
        SaveServerResult::Err(SaveServerErrorCode::InvalidAddress)
    );
    assert_eq!(h.controller.test_server(SERVER).await, probe_ok(""));
    assert_eq!(
        h.controller.test_server(SERVER).await,
        probe_fail(ProbeErrorCode::Timeout)
    );
    assert_eq!(
        h.controller.save_server(SERVER).await,
        SaveServerResult::Err(SaveServerErrorCode::InvalidAddress)
    );
    assert!(h.store.writes().is_empty());
    assert_eq!(h.surface.events(), vec!["local:connect"]);
}

#[tokio::test]
async fn rejects_save_server_for_a_different_origin_or_an_origin_url_refuses() {
    let h = setup(prompt_profile(), None, None);
    h.controller.start().await;
    assert_eq!(h.controller.test_server(SERVER).await, probe_ok(""));
    for candidate in [
        "https://other.example",
        "http://127.0.0.1:43123/",
        "https://example.org:0",
        "http://example.org:99999",
        "https://user:pass@example.org",
    ] {
        assert_eq!(
            h.controller.save_server(candidate).await,
            SaveServerResult::Err(SaveServerErrorCode::InvalidAddress),
            "{candidate}"
        );
    }
    assert!(h.store.writes().is_empty());
    assert_eq!(
        h.controller.save_server(SERVER).await,
        SaveServerResult::Ok {
            origin: SERVER.to_string()
        }
    );
    assert_eq!(h.store.writes(), vec![Some(SERVER.to_string())]);
}

#[tokio::test]
async fn ignores_a_stale_test_server_success_after_a_newer_probe_starts() {
    let (probe, _calls, mut rx) = control_probe();
    let h = setup_probe(prompt_profile(), None, None, None, probe);
    h.controller.start().await;
    let other = "https://other.example";
    let first_controller = h.controller.clone();
    let first = tokio::spawn(async move { first_controller.test_server(SERVER).await });
    let (first_origin, first_respond) = rx.recv().await.expect("first probe");
    assert_eq!(first_origin, SERVER);
    let second_controller = h.controller.clone();
    let second = tokio::spawn(async move { second_controller.test_server(other).await });
    let (second_origin, second_respond) = rx.recv().await.expect("second probe");
    assert_eq!(second_origin, other);
    let _ = second_respond.send(probe_ok(""));
    assert_eq!(second.await.expect("second task"), probe_ok(""));
    let _ = first_respond.send(probe_ok(""));
    assert_eq!(first.await.expect("first task"), probe_ok(""));
    assert_eq!(
        h.controller.save_server(SERVER).await,
        SaveServerResult::Err(SaveServerErrorCode::InvalidAddress)
    );
    assert_eq!(
        h.controller.save_server(other).await,
        SaveServerResult::Ok {
            origin: other.to_string()
        }
    );
    assert_eq!(h.store.writes(), vec![Some(other.to_string())]);
}

#[tokio::test]
async fn ignores_stale_test_server_results_after_leaving_connect_mode() {
    let (probe, _calls, mut rx) = control_probe();
    let h = setup_probe(prompt_profile(), Some(SERVER), None, None, probe);
    let controller = h.controller.clone();
    let starting = tokio::spawn(async move { controller.start().await });
    let (origin, respond) = rx.recv().await.expect("startup probe");
    assert_eq!(origin, SERVER);
    let _ = respond.send(probe_ok(""));
    starting.await.expect("start task");
    h.controller.open_connect_from_menu().await;
    let other = "https://other.example";
    let test_controller = h.controller.clone();
    let pending = tokio::spawn(async move { test_controller.test_server(other).await });
    let (test_origin, test_respond) = rx.recv().await.expect("test probe");
    assert_eq!(test_origin, other);
    h.controller.cancel(Some(CancelAction::Back)).await;
    assert_eq!(h.controller.mode().await, ShellMode::Remote);
    let _ = test_respond.send(probe_ok(""));
    let _ = pending.await.expect("test task");
    h.controller.open_connect_from_menu().await;
    assert_eq!(
        h.controller.save_server(other).await,
        SaveServerResult::Err(SaveServerErrorCode::InvalidAddress)
    );
    assert_eq!(
        h.surface.events().last().map(String::as_str),
        Some("local:connect")
    );
}

#[tokio::test]
async fn ignores_a_stale_deferred_offline_retry_that_succeeds_after_opening_connect() {
    let (probe, _calls, mut rx) = control_probe();
    let h = setup_probe(prompt_profile(), Some(SERVER), None, None, probe);
    let controller = h.controller.clone();
    let starting = tokio::spawn(async move { controller.start().await });
    let (origin, respond) = rx.recv().await.expect("startup probe");
    assert_eq!(origin, SERVER);
    let _ = respond.send(probe_fail(ProbeErrorCode::Unreachable));
    starting.await.expect("start task");
    assert_eq!(h.controller.mode().await, ShellMode::Offline);
    let retry_controller = h.controller.clone();
    let retrying = tokio::spawn(async move { retry_controller.retry().await });
    let (retry_origin, retry_respond) = rx.recv().await.expect("retry probe");
    assert_eq!(retry_origin, SERVER);
    h.controller.cancel(Some(CancelAction::ChangeServer)).await;
    assert_eq!(h.controller.mode().await, ShellMode::Connect);
    assert!(!h.controller.offline_timer_active().await);
    h.surface.clear_events();
    let _ = retry_respond.send(probe_ok(""));
    let _ = retrying.await.expect("retry task");
    assert_eq!(h.controller.mode().await, ShellMode::Connect);
    assert!(h.surface.events().is_empty());
    assert!(!h.controller.offline_timer_active().await);
}

#[tokio::test]
async fn ignores_a_stale_deferred_offline_retry_that_fails_after_opening_connect() {
    let (probe, _calls, mut rx) = control_probe();
    let h = setup_probe(prompt_profile(), Some(SERVER), None, None, probe);
    let controller = h.controller.clone();
    let starting = tokio::spawn(async move { controller.start().await });
    let (origin, respond) = rx.recv().await.expect("startup probe");
    assert_eq!(origin, SERVER);
    let _ = respond.send(probe_fail(ProbeErrorCode::Unreachable));
    starting.await.expect("start task");
    let retry_controller = h.controller.clone();
    let retrying = tokio::spawn(async move { retry_controller.retry().await });
    let (retry_origin, retry_respond) = rx.recv().await.expect("retry probe");
    assert_eq!(retry_origin, SERVER);
    h.controller.cancel(Some(CancelAction::ChangeServer)).await;
    h.surface.clear_events();
    let _ = retry_respond.send(probe_fail(ProbeErrorCode::Timeout));
    let _ = retrying.await.expect("retry task");
    assert_eq!(h.controller.mode().await, ShellMode::Connect);
    assert!(h.surface.events().is_empty());
    assert!(!h.controller.offline_timer_active().await);
}

#[tokio::test]
async fn stops_timers_and_ignores_old_probe_results_when_the_window_closes() {
    let (probe, _calls, mut rx) = control_probe();
    let h = setup_probe(prompt_profile(), Some(SERVER), None, None, probe);
    let controller = h.controller.clone();
    let starting = tokio::spawn(async move { controller.start().await });
    let (origin, respond) = rx.recv().await.expect("startup probe");
    assert_eq!(origin, SERVER);
    let _ = respond.send(probe_fail(ProbeErrorCode::Unreachable));
    starting.await.expect("start task");
    let retry_controller = h.controller.clone();
    let retrying = tokio::spawn(async move { retry_controller.retry().await });
    let (retry_origin, retry_respond) = rx.recv().await.expect("retry probe");
    assert_eq!(retry_origin, SERVER);
    h.controller.handle_window_closed().await;
    assert!(!h.controller.offline_timer_active().await);
    let _ = retry_respond.send(probe_ok(""));
    let _ = retrying.await.expect("retry task");
    assert_eq!(h.controller.mode().await, ShellMode::Offline);
    assert_eq!(h.surface.events(), vec!["local:offline"]);
    h.controller.resume().await;
    assert_eq!(
        h.surface.events(),
        vec!["local:offline".to_string(), "local:offline".to_string()]
    );
    assert!(h.controller.offline_timer_active().await);
    h.controller.dispose().await;
    assert!(!h.controller.offline_timer_active().await);
}

#[tokio::test]
async fn shows_the_setup_page_on_a_clean_local_profile_without_starting_the_server() {
    let local = Arc::new(FakeLocal::new());
    let probe = Arc::new(ImmediateProbe::new(Vec::new()));
    let h = setup_probe(
        local_profile(),
        None,
        None,
        Some(local.clone()),
        probe.clone(),
    );
    h.controller.start().await;
    assert_eq!(h.controller.mode().await, ShellMode::Setup);
    assert_eq!(h.surface.events(), vec!["local:setup"]);
    assert!(probe.calls().is_empty());
    assert_eq!(local.start_calls(), 0);
    assert_eq!(h.store.settings().server_kind, None);
    let state = h.controller.server_state().await;
    assert_eq!(state.server, None);
    assert!(!state.can_cancel);
    assert!(state.local.enabled);
    assert_eq!(state.local.server_kind, None);
    assert_eq!(state.local.origin.as_deref(), Some(MANAGED));
}

#[tokio::test]
async fn still_opens_the_connect_page_on_a_prompt_profile_without_local() {
    let h = setup(prompt_profile(), None, None);
    h.controller.start().await;
    assert_eq!(h.controller.mode().await, ShellMode::Connect);
    assert_eq!(h.surface.events(), vec!["local:connect"]);
    assert!(!h.controller.server_state().await.local.enabled);
}

#[tokio::test]
async fn starts_the_local_server_probes_the_managed_origin_and_opens_the_console() {
    let local = Arc::new(FakeLocal::new());
    let probe = Arc::new(ImmediateProbe::new(vec![probe_ok(MANAGED_LOGIN)]));
    let h = setup_probe(
        local_profile(),
        None,
        Some(ServerKind::Local),
        Some(local.clone()),
        probe.clone(),
    );
    h.controller.start().await;
    assert_eq!(local.start_calls(), 1);
    assert_eq!(probe.calls(), vec![MANAGED.to_string()]);
    assert_eq!(h.controller.mode().await, ShellMode::Remote);
    assert_eq!(h.surface.events(), vec![format!("remote:{MANAGED}")]);
    let context = h.controller.guard_context().await;
    assert_eq!(context.server_origin.as_deref(), Some(MANAGED));
    assert_eq!(
        context.login_origin.as_deref(),
        Some("https://auth.example.com")
    );
    let state = h.controller.server_state().await;
    assert!(state.local.enabled);
    assert_eq!(state.local.server_kind, Some(ServerKind::Local));
    assert_eq!(state.local.origin.as_deref(), Some(MANAGED));
}

#[tokio::test]
async fn opens_the_setup_wizard_when_a_local_kind_is_not_configured_yet() {
    let local = Arc::new(FakeLocal::new());
    local.set_configured(false);
    let h = setup_local_kind(local.clone());
    h.controller.start().await;
    assert_eq!(h.controller.mode().await, ShellMode::Setup);
    assert_eq!(h.surface.events(), vec!["local:setup"]);
    assert_eq!(local.start_calls(), 0);
}

#[tokio::test]
async fn goes_offline_when_the_local_server_fails_to_start() {
    let local = Arc::new(FakeLocal::new());
    local.set_start_status(LocalServerStatus::Failed);
    let h = setup_local_kind(local);
    h.controller.start().await;
    assert_eq!(h.controller.mode().await, ShellMode::Offline);
    assert_eq!(h.surface.events(), vec!["local:offline"]);
    assert!(h.controller.offline_timer_active().await);
    let state = h.controller.server_state().await;
    assert!(state.local.enabled);
    assert_eq!(state.local.server_kind, Some(ServerKind::Local));
    assert_eq!(state.local.origin.as_deref(), Some(MANAGED));
}

#[tokio::test]
async fn keeps_a_saved_remote_server_untouched_when_the_local_profile_opens_it() {
    let local = Arc::new(FakeLocal::new());
    let probe = Arc::new(ImmediateProbe::new(Vec::new()));
    let h = setup_probe(
        local_profile(),
        Some(SERVER),
        None,
        Some(local.clone()),
        probe.clone(),
    );
    h.controller.start().await;
    assert_eq!(local.start_calls(), 0);
    assert_eq!(probe.calls(), vec![SERVER.to_string()]);
    assert_eq!(h.surface.events(), vec![format!("remote:{SERVER}")]);
    assert_eq!(h.controller.mode().await, ShellMode::Remote);
}

#[tokio::test]
async fn chooses_local_from_the_choice_page_stores_the_kind_and_opens_the_wizard_when_not_configured()
 {
    let local = Arc::new(FakeLocal::new());
    local.set_configured(false);
    let h = setup_probe(
        local_profile(),
        None,
        None,
        Some(local.clone()),
        Arc::new(ImmediateProbe::new(Vec::new())),
    );
    h.controller.start().await;
    h.controller.choose(ServerChoice::Local).await;
    assert_eq!(h.store.settings().server_kind, Some(ServerKind::Local));
    assert_eq!(h.store.settings().server, None);
    assert_eq!(h.controller.mode().await, ShellMode::Setup);
    assert_eq!(h.surface.events(), vec!["local:setup", "local:setup"]);
    assert_eq!(local.start_calls(), 0);
}

#[tokio::test]
async fn chooses_local_and_starts_directly_when_the_server_is_already_configured() {
    let local = Arc::new(FakeLocal::new());
    let probe = Arc::new(ImmediateProbe::new(Vec::new()));
    let h = setup_probe(
        local_profile(),
        None,
        None,
        Some(local.clone()),
        probe.clone(),
    );
    h.controller.start().await;
    h.controller.choose(ServerChoice::Local).await;
    assert_eq!(h.store.settings().server_kind, Some(ServerKind::Local));
    assert_eq!(local.start_calls(), 1);
    assert_eq!(probe.calls(), vec![MANAGED.to_string()]);
    assert_eq!(
        h.surface.events().last().map(String::as_str),
        Some(format!("remote:{MANAGED}").as_str())
    );
    assert_eq!(h.controller.mode().await, ShellMode::Remote);
}

#[tokio::test]
async fn chooses_remote_stops_the_local_server_clears_the_local_kind_and_opens_connect() {
    let local = Arc::new(FakeLocal::new());
    let h = setup_local_kind(local.clone());
    h.controller.start().await;
    assert_eq!(h.controller.mode().await, ShellMode::Remote);
    h.controller.choose(ServerChoice::Remote).await;
    assert_eq!(local.stop_calls(), 1);
    assert_eq!(h.store.settings().server_kind, None);
    assert_eq!(h.store.settings().server, None);
    assert_eq!(h.controller.mode().await, ShellMode::Connect);
    assert_eq!(
        h.surface.events().last().map(String::as_str),
        Some("local:connect")
    );
    assert!(!h.controller.server_state().await.can_cancel);
    assert_eq!(h.controller.server_state().await.local.server_kind, None);
    assert!(!h.controller.offline_timer_active().await);
}

#[tokio::test]
async fn chooses_remote_while_offline_with_a_saved_remote_server_and_keeps_cancel() {
    let saved = "https://remote.example.com";
    let local = Arc::new(FakeLocal::new());
    let probe = Arc::new(ImmediateProbe::new(vec![probe_fail(
        ProbeErrorCode::Unreachable,
    )]));
    let h = setup_probe(
        local_profile(),
        Some(saved),
        Some(ServerKind::Remote),
        Some(local),
        probe,
    );
    h.controller.start().await;
    h.controller.choose(ServerChoice::Remote).await;
    assert_eq!(h.store.settings().server.as_deref(), Some(saved));
    assert_eq!(h.controller.mode().await, ShellMode::Connect);
    assert!(h.controller.server_state().await.can_cancel);
    assert_eq!(
        h.surface.events().last().map(String::as_str),
        Some("local:connect")
    );
}

#[tokio::test]
async fn ignores_local_and_remote_choices_in_fixed_profiles() {
    let local = Arc::new(FakeLocal::new());
    let h = setup_probe(
        fixed_profile(),
        None,
        None,
        Some(local.clone()),
        Arc::new(ImmediateProbe::new(Vec::new())),
    );
    h.controller.start().await;
    let before = h.surface.events();
    h.controller.choose(ServerChoice::Local).await;
    h.controller.choose(ServerChoice::Remote).await;
    h.controller.open_change_server_from_menu().await;
    h.controller.open_local_from_menu().await;
    assert_eq!(h.surface.events(), before);
    assert_eq!(local.start_calls(), 0);
    assert!(h.store.writes().is_empty());
}

#[tokio::test]
async fn opens_the_choice_page_from_the_menu_and_returns_on_back() {
    let local = Arc::new(FakeLocal::new());
    let h = setup_probe(
        local_profile(),
        Some(SERVER),
        None,
        Some(local),
        Arc::new(ImmediateProbe::new(Vec::new())),
    );
    h.controller.start().await;
    assert_eq!(h.controller.mode().await, ShellMode::Remote);
    h.controller.open_change_server_from_menu().await;
    assert_eq!(h.controller.mode().await, ShellMode::Setup);
    assert_eq!(
        h.surface.events().last().map(String::as_str),
        Some("local:setup")
    );
    assert!(h.controller.server_state().await.can_cancel);
    h.controller.cancel(Some(CancelAction::Back)).await;
    assert_eq!(h.controller.mode().await, ShellMode::Remote);
    assert_eq!(
        h.surface.events().last().map(String::as_str),
        Some(format!("remote:{SERVER}").as_str())
    );
    assert!(!h.controller.server_state().await.can_cancel);
}

#[tokio::test]
async fn keeps_the_connect_page_for_change_server_on_non_local_profiles() {
    let h = setup(prompt_profile(), Some(SERVER), None);
    h.controller.start().await;
    h.controller.open_change_server_from_menu().await;
    assert_eq!(h.controller.mode().await, ShellMode::Connect);
    assert_eq!(
        h.surface.events().last().map(String::as_str),
        Some("local:connect")
    );
}

#[tokio::test]
async fn opens_the_local_server_page_from_the_menu_and_returns_to_the_console() {
    let local = Arc::new(FakeLocal::new());
    let h = setup_local_kind(local);
    h.controller.start().await;
    h.controller.open_local_from_menu().await;
    assert_eq!(h.controller.mode().await, ShellMode::Local);
    assert_eq!(
        h.surface.events().last().map(String::as_str),
        Some("local:localServer")
    );
    assert!(h.controller.server_state().await.can_cancel);
    h.controller.resume().await;
    assert_eq!(
        h.surface.events().last().map(String::as_str),
        Some("local:localServer")
    );
    h.controller.cancel(Some(CancelAction::Back)).await;
    assert_eq!(h.controller.mode().await, ShellMode::Remote);
    assert_eq!(
        h.surface.events().last().map(String::as_str),
        Some(format!("remote:{MANAGED}").as_str())
    );
}

#[tokio::test]
async fn opens_the_local_server_page_from_the_offline_link_and_returns_to_offline() {
    let local = Arc::new(FakeLocal::new());
    local.set_start_status(LocalServerStatus::Failed);
    let h = setup_local_kind(local);
    h.controller.start().await;
    assert_eq!(h.controller.mode().await, ShellMode::Offline);
    h.controller.choose(ServerChoice::Local).await;
    assert_eq!(h.controller.mode().await, ShellMode::Local);
    assert_eq!(
        h.surface.events().last().map(String::as_str),
        Some("local:localServer")
    );
    assert!(!h.controller.offline_timer_active().await);
    h.controller.cancel(Some(CancelAction::Back)).await;
    assert_eq!(h.controller.mode().await, ShellMode::Offline);
    assert_eq!(
        h.surface.events().last().map(String::as_str),
        Some("local:offline")
    );
    assert!(h.controller.offline_timer_active().await);
}

#[tokio::test]
async fn returns_from_connect_to_the_choice_page_without_touching_settings_or_starting_the_server()
{
    let local = Arc::new(FakeLocal::new());
    local.set_configured(false);
    let probe = Arc::new(ImmediateProbe::new(Vec::new()));
    let h = setup_probe(
        local_profile(),
        None,
        None,
        Some(local.clone()),
        probe.clone(),
    );
    h.controller.start().await;
    h.controller.choose(ServerChoice::Remote).await;
    assert_eq!(h.controller.mode().await, ShellMode::Connect);
    assert_eq!(h.surface.events(), vec!["local:setup", "local:connect"]);
    h.controller.back_to_choice().await;
    assert_eq!(h.controller.mode().await, ShellMode::Setup);
    assert!(!h.controller.server_state().await.can_cancel);
    assert_eq!(h.controller.server_state().await.local.server_kind, None);
    assert_eq!(
        h.surface.events(),
        vec!["local:setup", "local:connect", "local:setup"]
    );
    assert_eq!(local.start_calls(), 0);
    assert!(probe.calls().is_empty());
    assert!(h.store.writes().is_empty());
    assert_eq!(h.store.settings().server_kind, None);
    assert_eq!(h.store.settings().server, None);
}

#[tokio::test]
async fn ignores_back_to_choice_outside_connect_mode_and_on_non_local_or_fixed_profiles() {
    let local = Arc::new(FakeLocal::new());
    let remote = setup_probe(
        local_profile(),
        Some(SERVER),
        None,
        Some(local.clone()),
        Arc::new(ImmediateProbe::new(Vec::new())),
    );
    remote.controller.start().await;
    remote.controller.back_to_choice().await;
    assert_eq!(remote.controller.mode().await, ShellMode::Remote);
    assert_eq!(remote.surface.events(), vec![format!("remote:{SERVER}")]);

    let plain = setup(prompt_profile(), None, None);
    plain.controller.start().await;
    plain.controller.back_to_choice().await;
    assert_eq!(plain.controller.mode().await, ShellMode::Connect);
    assert_eq!(plain.surface.events(), vec!["local:connect"]);

    let fixed = setup(fixed_profile(), None, None);
    fixed.controller.start().await;
    fixed.controller.back_to_choice().await;
    assert_eq!(fixed.controller.mode().await, ShellMode::Remote);
    assert_eq!(
        fixed.surface.events(),
        vec!["remote:http://127.0.0.1:43123"]
    );
}

#[tokio::test]
async fn does_not_start_the_local_server_when_the_profile_does_not_allow_local() {
    let local = Arc::new(FakeLocal::new());
    let h = setup_probe(
        prompt_profile(),
        None,
        None,
        Some(local.clone()),
        Arc::new(ImmediateProbe::new(Vec::new())),
    );
    h.controller.start().await;
    h.controller.choose(ServerChoice::Local).await;
    assert_eq!(local.start_calls(), 0);
    assert_eq!(h.store.settings().server_kind, None);
    assert_eq!(h.controller.mode().await, ShellMode::Connect);
    assert_eq!(h.surface.events(), vec!["local:connect"]);
}

#[tokio::test]
async fn surfaces_the_wizard_when_starting_a_local_server_without_a_configured_port() {
    let local = Arc::new(FakeLocal::new());
    local.set_origin(None);
    local.set_start_status(LocalServerStatus::Failed);
    local.set_start_port(None);
    let h = setup_local_kind(local);
    h.controller.start().await;
    assert_eq!(h.controller.mode().await, ShellMode::Setup);
    assert_eq!(
        h.surface.events().last().map(String::as_str),
        Some("local:setup")
    );
}

#[tokio::test]
async fn fixed_mode_uses_only_the_profile_origin_and_never_offers_change_server() {
    let probe = Arc::new(ImmediateProbe::new(Vec::new()));
    let h = setup_probe(
        fixed_profile(),
        Some("https://evil.example"),
        None,
        None,
        probe.clone(),
    );
    h.controller.start().await;
    let fixed_url = "http://127.0.0.1:43123";
    assert_eq!(probe.calls(), vec![fixed_url.to_string()]);
    assert_eq!(h.surface.events(), vec![format!("remote:{fixed_url}")]);
    let state = h.controller.server_state().await;
    assert_eq!(state.server.as_deref(), Some(fixed_url));
    assert!(!state.can_cancel);
    assert_eq!(
        h.store.settings().server.as_deref(),
        Some("https://evil.example")
    );
    assert!(h.store.writes().is_empty());
    h.controller.open_connect_from_menu().await;
    h.controller.cancel(Some(CancelAction::ChangeServer)).await;
    assert_eq!(h.surface.events(), vec![format!("remote:{fixed_url}")]);
    assert_eq!(
        h.controller.save_server(fixed_url).await,
        SaveServerResult::Err(SaveServerErrorCode::NotPromptMode)
    );
    assert!(h.store.writes().is_empty());
}

#[tokio::test]
async fn fixed_mode_opens_the_offline_page_on_failure_and_retries_the_fixed_origin() {
    let probe = Arc::new(ImmediateProbe::new(vec![
        probe_fail(ProbeErrorCode::Unreachable),
        probe_ok(""),
    ]));
    let h = setup_probe(
        fixed_profile(),
        Some("https://evil.example"),
        None,
        None,
        probe.clone(),
    );
    let fixed_url = "http://127.0.0.1:43123";
    h.controller.start().await;
    assert_eq!(h.surface.events(), vec!["local:offline"]);
    let state = h.controller.server_state().await;
    assert_eq!(state.server.as_deref(), Some(fixed_url));
    assert!(!state.can_cancel);
    assert_eq!(
        h.controller.guard_context().await.server_origin.as_deref(),
        Some(fixed_url)
    );
    h.controller.cancel(Some(CancelAction::ChangeServer)).await;
    assert_eq!(h.controller.mode().await, ShellMode::Offline);
    assert_eq!(h.surface.events(), vec!["local:offline"]);
    assert_eq!(h.controller.retry().await, RetryResult::Ok);
    assert_eq!(
        probe.calls(),
        vec![fixed_url.to_string(), fixed_url.to_string()]
    );
    assert_eq!(
        h.surface.events().last().map(String::as_str),
        Some(format!("remote:{fixed_url}").as_str())
    );
    assert!(!h.controller.offline_timer_active().await);
}

#[test]
fn initial_server_origin_picks_fixed_saved_local_and_dev_origins() {
    let mut settings = empty_settings();
    assert_eq!(
        initial_server_origin(&prompt_profile(), &settings, None),
        None
    );
    assert_eq!(
        initial_server_origin(&fixed_profile(), &settings, None),
        Some("http://127.0.0.1:43123".to_string())
    );
    assert_eq!(
        initial_server_origin(&fixed_profile(), &settings, Some("http://127.0.0.1:9999")),
        Some("http://127.0.0.1:9999".to_string())
    );
    settings.server = Some("https://harness.example.com".to_string());
    settings.server_kind = Some(ServerKind::Remote);
    assert_eq!(
        initial_server_origin(&prompt_profile(), &settings, None),
        Some("https://harness.example.com".to_string())
    );
    settings.server = None;
    settings.server_kind = Some(ServerKind::Local);
    assert_eq!(
        initial_server_origin(&prompt_profile(), &settings, None),
        None
    );
}

#[test]
fn remote_load_failure_requires_missing_ready_beacon_and_times_out() {
    assert!(!remote_load_failed(true, REMOTE_LOAD_TIMEOUT_MS + 1, None));
    assert!(!remote_load_failed(false, 0, None));
    assert!(!remote_load_failed(
        false,
        REMOTE_LOAD_TIMEOUT_MS - 1,
        Some(REMOTE_LOAD_FINISHED_GRACE_MS - 1)
    ));
    assert!(remote_load_failed(
        false,
        REMOTE_LOAD_TIMEOUT_MS - 1,
        Some(REMOTE_LOAD_FINISHED_GRACE_MS)
    ));
    assert!(remote_load_failed(false, REMOTE_LOAD_TIMEOUT_MS, None));
}
