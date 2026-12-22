use crate::background::BackgroundState;
use async_trait::async_trait;
#[cfg(not(target_os = "linux"))]
use poph_desktop_tauri_core::guards::REMOTE_LOAD_ERROR_CODE;
use poph_desktop_tauri_core::guards::{
    BridgeScriptConfig, GuardContext, bridge_script_update_needed, is_allowed_external_url,
    local_app_origin, render_bridge_init_script,
};
use poph_desktop_tauri_core::local::controller::LocalServerController;
use poph_desktop_tauri_core::locale::Locale;
use poph_desktop_tauri_core::probe::{ProbeErrorCode, ProbeResult, ReqwestClient, probe_server};
use poph_desktop_tauri_core::settings::{ServerKind, Settings, SettingsStore};
#[cfg(not(target_os = "linux"))]
use poph_desktop_tauri_core::shell::remote_load_failed;
use poph_desktop_tauri_core::shell::{
    AppPage, ProbePort, ShellController, ShellSettings, ShellSurface,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, Url, WebviewWindow, ipc::CapabilityBuilder};

pub const BRIDGE_BUNDLE: &str = include_str!("../gen/bridge-init.js");
const REMOTE_CAPABILITY_PERMISSIONS: [&str; 5] = [
    "allow-console-host-is-supported",
    "allow-console-host-notify",
    "allow-console-host-local-session",
    "core:event:allow-listen",
    "core:event:allow-unlisten",
];
#[cfg(not(target_os = "linux"))]
const REMOTE_CAPABILITY_PERMISSIONS_EXTRA: [&str; 1] = ["allow-console-host-page-ready"];
#[cfg(target_os = "linux")]
const REMOTE_CAPABILITY_PERMISSIONS_EXTRA: [&str; 0] = [];
const EXTERNAL_OPEN_DEDUPE_MS: u64 = 250;

#[cfg(not(target_os = "linux"))]
pub type BridgeRebuilder = Arc<dyn Fn(Option<&str>) -> bool + Send + Sync>;

pub fn app_origin() -> &'static str {
    local_app_origin()
}

pub fn render_bridge_script(server_origin: Option<&str>) -> String {
    let config = BridgeScriptConfig {
        app_origin: app_origin().to_string(),
        server_origin: server_origin.map(str::to_string),
        report_page_ready: cfg!(not(target_os = "linux")),
    };
    render_bridge_init_script(&config, BRIDGE_BUNDLE)
}

#[derive(Clone, Debug)]
pub struct GuardState {
    pub context: GuardContext,
    pub local_contents: bool,
}

pub struct Shared {
    pub app_origin: String,
    pub window_label: String,
    app_handle: AppHandle,
    guard: Mutex<GuardState>,
    added_capabilities: Mutex<HashSet<String>>,
    bridge_state: Mutex<Option<Option<String>>>,
    recent_external: Mutex<HashMap<String, Instant>>,
    child_counter: AtomicU64,
    smoke_notifier: AtomicBool,
    smoke_hooks: AtomicBool,
    rebuilding_window: AtomicBool,
    remote_load_started: AtomicU64,
    remote_load_ready: AtomicU64,
    #[cfg(not(target_os = "linux"))]
    remote_load_finished: AtomicU64,
    #[cfg(not(target_os = "linux"))]
    bridge_rebuilder: Mutex<Option<BridgeRebuilder>>,
}

impl Shared {
    pub fn new(app_handle: AppHandle, app_origin: String, window_label: String) -> Self {
        let context = GuardContext {
            server_origin: None,
            login_origin: None,
            app_origin: app_origin.clone(),
        };
        Self {
            app_origin,
            window_label,
            app_handle,
            guard: Mutex::new(GuardState {
                context,
                local_contents: true,
            }),
            added_capabilities: Mutex::new(HashSet::new()),
            bridge_state: Mutex::new(None),
            recent_external: Mutex::new(HashMap::new()),
            child_counter: AtomicU64::new(0),
            smoke_notifier: AtomicBool::new(false),
            smoke_hooks: AtomicBool::new(false),
            rebuilding_window: AtomicBool::new(false),
            remote_load_started: AtomicU64::new(0),
            remote_load_ready: AtomicU64::new(0),
            #[cfg(not(target_os = "linux"))]
            remote_load_finished: AtomicU64::new(0),
            #[cfg(not(target_os = "linux"))]
            bridge_rebuilder: Mutex::new(None),
        }
    }

    pub fn app_handle(&self) -> &AppHandle {
        &self.app_handle
    }

    pub fn main_window(&self) -> Option<WebviewWindow> {
        self.app_handle.get_webview_window(&self.window_label)
    }

    pub fn guard_context(&self) -> GuardContext {
        self.guard.lock().unwrap().context.clone()
    }

    pub fn guard_state(&self) -> GuardState {
        self.guard.lock().unwrap().clone()
    }

    pub fn set_local_contents(&self, local: bool) {
        self.guard.lock().unwrap().local_contents = local;
    }

    pub fn set_smoke_notifier(&self, enabled: bool) {
        self.smoke_notifier.store(enabled, Ordering::SeqCst);
    }

    pub fn set_smoke_hooks(&self, enabled: bool) {
        self.smoke_hooks.store(enabled, Ordering::SeqCst);
    }

    pub fn smoke_hooks(&self) -> bool {
        self.smoke_hooks.load(Ordering::SeqCst)
    }

    #[cfg(not(target_os = "linux"))]
    pub fn set_rebuilding_window(&self, rebuilding: bool) {
        self.rebuilding_window.store(rebuilding, Ordering::SeqCst);
    }

    pub fn is_rebuilding_window(&self) -> bool {
        self.rebuilding_window.load(Ordering::SeqCst)
    }

    #[cfg(not(target_os = "linux"))]
    pub fn set_bridge_rebuilder(&self, rebuilder: BridgeRebuilder) {
        *self.bridge_rebuilder.lock().unwrap() = Some(rebuilder);
    }

    #[cfg(not(target_os = "linux"))]
    pub fn mark_bridge_installed(&self, server_origin: Option<&str>) {
        *self.bridge_state.lock().unwrap() = Some(server_origin.map(str::to_string));
    }

    pub fn note_remote_page_ready(&self) {
        let generation = self.remote_load_started.load(Ordering::SeqCst);
        self.remote_load_ready.store(generation, Ordering::SeqCst);
    }

    #[cfg(not(target_os = "linux"))]
    pub fn note_remote_page_finished(&self) {
        let generation = self.remote_load_started.load(Ordering::SeqCst);
        self.remote_load_finished
            .store(generation, Ordering::SeqCst);
    }

    #[cfg(not(target_os = "linux"))]
    pub fn begin_remote_load(self: &Arc<Self>, origin: &str) -> u64 {
        let generation = self.remote_load_started.fetch_add(1, Ordering::SeqCst) + 1;
        let shared = self.clone();
        let watched_origin = origin.to_string();
        tauri::async_runtime::spawn(async move {
            let start = Instant::now();
            let mut finished_at: Option<Instant> = None;
            loop {
                if shared.remote_load_started.load(Ordering::SeqCst) != generation {
                    return;
                }
                if shared.remote_load_ready.load(Ordering::SeqCst) >= generation {
                    return;
                }
                if finished_at.is_none()
                    && shared.remote_load_finished.load(Ordering::SeqCst) >= generation
                {
                    finished_at = Some(Instant::now());
                }
                let elapsed_ms = start.elapsed().as_millis() as u64;
                let finished_age_ms = finished_at.map(|time| time.elapsed().as_millis() as u64);
                if remote_load_failed(false, elapsed_ms, finished_age_ms) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            if shared.remote_load_started.load(Ordering::SeqCst) != generation {
                return;
            }
            if shared.remote_load_ready.load(Ordering::SeqCst) >= generation {
                return;
            }
            if shared.guard_context().server_origin.as_deref() != Some(watched_origin.as_str()) {
                return;
            }
            let shell = shared
                .app_handle
                .try_state::<AppState>()
                .map(|state| state.shell.clone());
            if let Some(shell) = shell {
                shell
                    .handle_remote_fail_load(REMOTE_LOAD_ERROR_CODE, true)
                    .await;
            }
        });
        generation
    }

    #[cfg(not(target_os = "linux"))]
    pub fn fail_remote_load(self: &Arc<Self>, origin: &str) {
        let shared = self.clone();
        let watched_origin = origin.to_string();
        tauri::async_runtime::spawn(async move {
            if shared.guard_context().server_origin.as_deref() != Some(watched_origin.as_str()) {
                return;
            }
            let shell = shared
                .app_handle
                .try_state::<AppState>()
                .map(|state| state.shell.clone());
            if let Some(shell) = shell {
                shell
                    .handle_remote_fail_load(REMOTE_LOAD_ERROR_CODE, true)
                    .await;
            }
        });
    }

    pub fn set_guard_context(&self, context: &GuardContext) {
        {
            let mut guard = self.guard.lock().unwrap();
            guard.context = context.clone();
        }
        self.ensure_capabilities(context);
        self.update_bridge_script(context.server_origin.as_deref());
    }

    pub fn ensure_capabilities(&self, context: &GuardContext) {
        let mut origins: Vec<String> = Vec::new();
        if let Some(server_origin) = &context.server_origin {
            origins.push(server_origin.clone());
        }
        if let Some(login_origin) = &context.login_origin
            && !origins.contains(login_origin)
        {
            origins.push(login_origin.clone());
        }
        for origin in origins {
            let mut added = self.added_capabilities.lock().unwrap();
            if added.contains(&origin) {
                continue;
            }
            let pattern = format!("{origin}/*");
            let mut capability = CapabilityBuilder::new(capability_identifier(&origin))
                .local(false)
                .window(self.window_label.clone())
                .webview(self.window_label.clone())
                .remote(pattern);
            for permission in REMOTE_CAPABILITY_PERMISSIONS {
                capability = capability.permission(permission);
            }
            for permission in REMOTE_CAPABILITY_PERMISSIONS_EXTRA {
                capability = capability.permission(permission);
            }
            if self.smoke_notifier.load(Ordering::SeqCst) {
                capability = capability.permission("allow-smoke-notify-click");
            }
            if self.smoke_hooks.load(Ordering::SeqCst) {
                capability = capability
                    .permission("allow-smoke-menu-event")
                    .permission("allow-smoke-menu-state")
                    .permission("allow-smoke-window-state");
            }
            if self.app_handle.add_capability(capability).is_ok() {
                added.insert(origin);
            }
        }
    }

    pub fn update_bridge_script(&self, server_origin: Option<&str>) {
        let current = server_origin.map(str::to_string);
        let installed = self.bridge_state.lock().unwrap().clone();
        if !bridge_script_update_needed(
            installed.as_ref().map(|origin| origin.as_deref()),
            current.as_deref(),
        ) {
            return;
        }
        #[cfg(target_os = "linux")]
        {
            let Some(window) = self.main_window() else {
                return;
            };
            let source = render_bridge_script(current.as_deref());
            let result = window.with_webview(move |platform| {
                install_webkit_user_script(platform, source);
            });
            if result.is_ok() {
                *self.bridge_state.lock().unwrap() = Some(current);
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let rebuilder = self.bridge_rebuilder.lock().unwrap().clone();
            let Some(rebuilder) = rebuilder else {
                return;
            };
            if rebuilder(current.as_deref()) {
                *self.bridge_state.lock().unwrap() = Some(current);
            }
        }
    }

    pub fn set_clipboard_access(&self, enabled: bool) {
        let Some(window) = self.main_window() else {
            return;
        };
        let _ = window.with_webview(move |platform| {
            set_webkit_clipboard_access(platform, enabled);
        });
    }

    pub fn open_external(&self, url: &str) {
        if !is_allowed_external_url(url) {
            return;
        }
        {
            let mut recent = self.recent_external.lock().unwrap();
            let now = Instant::now();
            if let Some(previous) = recent.get(url)
                && now.duration_since(*previous) < Duration::from_millis(EXTERNAL_OPEN_DEDUPE_MS)
            {
                return;
            }
            if recent.len() > 32 {
                recent.clear();
            }
            recent.insert(url.to_string(), now);
        }
        let _ = crate::opener::open_path(url);
    }

    pub fn next_child_id(&self) -> u64 {
        self.child_counter.fetch_add(1, Ordering::SeqCst)
    }
}

pub fn capability_identifier(origin: &str) -> String {
    let suffix: String = origin
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character
            } else {
                '-'
            }
        })
        .collect();
    format!("remote-console-{suffix}")
}

#[cfg(target_os = "linux")]
fn install_webkit_user_script(platform: tauri::webview::PlatformWebview, source: String) {
    use webkit2gtk::{
        UserContentInjectedFrames, UserContentManagerExt, UserScript, UserScriptInjectionTime,
        WebViewExt,
    };
    let webview = platform.inner();
    let Some(manager) = webview.user_content_manager() else {
        return;
    };
    BRIDGE_SCRIPT.with(|cell| {
        let mut slot = cell.borrow_mut();
        if let Some(previous) = slot.take() {
            manager.remove_script(&previous);
        }
        let script = UserScript::new(
            &source,
            UserContentInjectedFrames::TopFrame,
            UserScriptInjectionTime::Start,
            &[],
            &[],
        );
        manager.add_script(&script);
        *slot = Some(script);
    });
}

#[cfg(not(target_os = "linux"))]
fn install_webkit_user_script(_platform: tauri::webview::PlatformWebview, _source: String) {}

#[cfg(target_os = "linux")]
thread_local! {
    static BRIDGE_SCRIPT: std::cell::RefCell<Option<webkit2gtk::UserScript>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(target_os = "linux")]
fn set_webkit_clipboard_access(platform: tauri::webview::PlatformWebview, enabled: bool) {
    use webkit2gtk::{SettingsExt, WebViewExt};
    if let Some(settings) = platform.inner().settings() {
        settings.set_javascript_can_access_clipboard(enabled);
    }
}

#[cfg(not(target_os = "linux"))]
fn set_webkit_clipboard_access(_platform: tauri::webview::PlatformWebview, _enabled: bool) {}

#[allow(dead_code)]
pub struct AppState {
    pub shared: Arc<Shared>,
    pub shell: Arc<ShellController>,
    pub settings: Arc<Mutex<SettingsStore>>,
    pub profile_dir: PathBuf,
    pub locale: Locale,
    pub user_data_dir: PathBuf,
    pub webview_data_dir: Option<PathBuf>,
    pub server_data_dir: Option<PathBuf>,
    pub local: Arc<LocalServerController>,
    pub background: Arc<BackgroundState>,
}

pub struct StorePort {
    store: Arc<Mutex<SettingsStore>>,
}

impl StorePort {
    pub fn new(store: Arc<Mutex<SettingsStore>>) -> Self {
        Self { store }
    }
}

impl ShellSettings for StorePort {
    fn load(&self) -> Result<Settings, String> {
        Ok(self.store.lock().unwrap().load())
    }

    fn set_server(&self, server: Option<&str>) -> Result<Settings, String> {
        self.store
            .lock()
            .unwrap()
            .set_server(server)
            .map_err(|error| error.to_string())
    }

    fn set_server_kind(&self, server_kind: Option<ServerKind>) -> Result<Settings, String> {
        self.store
            .lock()
            .unwrap()
            .set_server_kind(server_kind)
            .map_err(|error| error.to_string())
    }
}

pub struct AppSurface {
    shared: Arc<Shared>,
}

impl AppSurface {
    pub fn new(shared: Arc<Shared>) -> Self {
        Self { shared }
    }
}

impl ShellSurface for AppSurface {
    fn set_guard_context(&self, context: &GuardContext) {
        self.shared.set_guard_context(context);
    }

    fn load_local(&self, page: AppPage) {
        self.shared.set_local_contents(true);
        self.shared.set_clipboard_access(false);
        let Some(window) = self.shared.main_window() else {
            return;
        };
        let url = page.url(&self.shared.app_origin);
        if let Ok(parsed) = Url::parse(&url) {
            let _ = window.navigate(parsed);
        }
    }

    fn load_remote(&self, url: &str) {
        self.shared.set_local_contents(false);
        self.shared.set_clipboard_access(true);
        let Some(window) = self.shared.main_window() else {
            return;
        };
        if let Ok(parsed) = Url::parse(url) {
            #[cfg(not(target_os = "linux"))]
            self.shared.begin_remote_load(url);
            let result = window.navigate(parsed);
            #[cfg(not(target_os = "linux"))]
            if result.is_err() {
                self.shared.fail_remote_load(url);
            }
            #[cfg(target_os = "linux")]
            let _ = result;
        }
    }

    fn is_visible(&self) -> bool {
        self.shared
            .main_window()
            .and_then(|window| window.is_visible().ok())
            .unwrap_or(false)
    }

    fn is_minimized(&self) -> bool {
        self.shared
            .main_window()
            .and_then(|window| window.is_minimized().ok())
            .unwrap_or(false)
    }

    fn is_destroyed(&self) -> bool {
        self.shared.main_window().is_none()
    }
}

pub struct HttpProbe;

#[async_trait]
impl ProbePort for HttpProbe {
    async fn probe(&self, origin: &str) -> ProbeResult {
        let origin = origin.to_string();
        tokio::task::spawn_blocking(move || probe_server(&origin, &ReqwestClient::new()))
            .await
            .unwrap_or(ProbeResult::Err(ProbeErrorCode::Unreachable))
    }
}

pub fn create_private_dir(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)?;
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(path)?;
    }
    Ok(())
}

pub fn detect_locale() -> Locale {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = std::env::var(key)
            && !value.trim().is_empty()
        {
            return poph_desktop_tauri_core::locale::resolve_locale(&value);
        }
    }
    Locale::EnUs
}

pub fn load_profile_logo(profile_dir: &Path) -> Option<String> {
    use base64::Engine;
    const MAX_LOGO_BYTES: u64 = 2 * 1024 * 1024;
    for (file, mime) in [("icon.png", "image/png"), ("icon.svg", "image/svg+xml")] {
        let path = profile_dir.join("icons").join(file);
        let Ok(metadata) = std::fs::metadata(&path) else {
            continue;
        };
        if metadata.len() == 0 || metadata.len() > MAX_LOGO_BYTES {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        return Some(format!(
            "data:{mime};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        ));
    }
    None
}
