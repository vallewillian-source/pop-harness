use crate::shell_glue::AppState;
use crate::tray;
use poph_desktop_tauri_core::background::{
    ApplyLoginItemDeps, BackgroundMode, BackgroundModeDeps, BackgroundPlatform, LoginItemQueryDeps,
    apply_login_item, login_item_enabled, parse_background_arg, resolve_home_dir,
};
use poph_desktop_tauri_core::local::controller::{
    LocalControllerOptions, LocalServerController, OpenPathFn, StartAtLoginFn,
};
use poph_desktop_tauri_core::local::paths::{
    ServerDirOptions, ServerPaths, ServerPlatform, resolve_server_paths,
};
use poph_desktop_tauri_core::local::secrets::SecretsOptions;
use poph_desktop_tauri_core::local::types::LocalServerEnv;
use poph_desktop_tauri_core::locale::Locale;
use poph_desktop_tauri_core::probe::{HttpClient, HttpError, HttpResponse, ReqwestClient};
use poph_desktop_tauri_core::product::ProductProfile;
use poph_desktop_tauri_core::settings::{ServerKind, SettingsStore};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager, RunEvent, WebviewWindow, Window, WindowEvent};

pub fn parse_background_flag(argv: &[String]) -> bool {
    parse_background_arg(argv)
}

fn current_platform() -> BackgroundPlatform {
    if cfg!(target_os = "windows") {
        BackgroundPlatform::Windows
    } else if cfg!(target_os = "macos") {
        BackgroundPlatform::Macos
    } else {
        BackgroundPlatform::Linux
    }
}

fn sync_login_item(product_name: &str, executable_name: &str, app_id: &str, enabled: bool) {
    let executable_path = std::env::current_exe()
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    let platform = current_platform();
    let env_lookup = |name: &str| std::env::var(name).ok();
    let home_dir = resolve_home_dir(&platform, &env_lookup).unwrap_or_default();
    let deps = ApplyLoginItemDeps {
        platform,
        enabled,
        home_dir: &home_dir,
        env: &env_lookup,
        executable_path: &executable_path,
        executable_name,
        product_name,
        app_id,
        set_login_item_settings: None,
        write_autostart_file: None,
        remove_autostart_file: None,
    };
    let _ = apply_login_item(&deps);
}

pub fn start_at_login_enabled(profile: &ProductProfile) -> bool {
    let platform = current_platform();
    let env_lookup = |name: &str| std::env::var(name).ok();
    let home_dir = resolve_home_dir(&platform, &env_lookup).unwrap_or_default();
    let executable_path = std::env::current_exe()
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    let deps = LoginItemQueryDeps {
        platform,
        home_dir: &home_dir,
        env: &env_lookup,
        executable_path: &executable_path,
        executable_name: &profile.executable_name,
        product_name: &profile.product_name,
        app_id: &profile.app_id,
    };
    login_item_enabled(&deps)
}

pub fn apply_initial_login_item(profile: &ProductProfile, enabled: bool) {
    if start_at_login_enabled(profile) == enabled {
        return;
    }
    sync_login_item(
        &profile.product_name,
        &profile.executable_name,
        &profile.app_id,
        enabled,
    );
}

pub fn apply_start_hidden(window: &WebviewWindow, hidden: bool) {
    if hidden {
        let _ = window.hide();
    }
}

struct LocalHttpClient;

impl HttpClient for LocalHttpClient {
    fn get(&self, url: &str, timeout: std::time::Duration) -> Result<HttpResponse, HttpError> {
        ReqwestClient::new().get(url, timeout)
    }
}

pub fn resolve_paths(
    platform: ServerPlatform,
    home_dir: &str,
    env_lookup: &dyn Fn(&str) -> Option<String>,
    identifier: &str,
    override_dir: Option<&str>,
) -> ServerPaths {
    let mut options = ServerDirOptions::new(platform, home_dir, env_lookup, identifier);
    options.override_dir = override_dir;
    resolve_server_paths(&options)
}

pub fn create_local_controller(
    app_handle: &AppHandle,
    profile: &ProductProfile,
    locale: Locale,
    settings: Arc<Mutex<SettingsStore>>,
    is_packaged: bool,
    server_data_override: Option<&Path>,
) -> Arc<LocalServerController> {
    let platform = ServerPlatform::current();
    let home_dir = std::env::var("HOME").unwrap_or_default();
    let env_lookup = |name: &str| std::env::var(name).ok();
    let override_text = server_data_override.map(|path| path.to_string_lossy().into_owned());
    let paths = resolve_paths(
        platform,
        &home_dir,
        &env_lookup,
        &profile.app_id,
        override_text.as_deref(),
    );
    let parent_env: LocalServerEnv = std::env::vars().collect();
    let resources_path = app_handle
        .path()
        .resource_dir()
        .ok()
        .map(|path| path.to_string_lossy().into_owned());
    let product_name = profile.product_name.clone();
    let executable_name = profile.executable_name.clone();
    let app_id = profile.app_id.clone();
    let open_path: OpenPathFn = Arc::new(|path: &str| crate::opener::open_path(path));
    let on_start_at_login_change: StartAtLoginFn = Arc::new(move |enabled| {
        sync_login_item(&product_name, &executable_name, &app_id, enabled);
    });
    let mut options = LocalControllerOptions::new(paths, settings);
    options.platform = platform;
    options.parent_env = parent_env;
    options.secrets = SecretsOptions::new();
    options.is_packaged = is_packaged;
    options.resources_path = resources_path;
    options.supervisor_http = Some(Arc::new(LocalHttpClient));
    options.open_path = Some(open_path);
    options.default_locale = Some(locale.as_str().to_string());
    options.on_start_at_login_change = Some(on_start_at_login_change);
    Arc::new(LocalServerController::new(options))
}

struct AppBackgroundDeps {
    app_handle: AppHandle,
    settings: Arc<Mutex<SettingsStore>>,
    local: Arc<LocalServerController>,
}

impl BackgroundModeDeps for AppBackgroundDeps {
    fn server_kind(&self) -> Option<ServerKind> {
        self.settings
            .lock()
            .expect("settings lock")
            .get()
            .server_kind
    }

    fn is_keep_running(&self) -> bool {
        self.settings
            .lock()
            .expect("settings lock")
            .get()
            .local
            .keep_running
    }

    fn is_server_active(&self) -> bool {
        self.local.is_active()
    }

    fn hide_window(&self) {
        if let Some(window) = self.app_handle.get_webview_window("main") {
            let _ = window.hide();
        }
    }

    fn present_window(&self) {
        if let Some(window) = self.app_handle.get_webview_window("main") {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        }
    }

    fn reopen_window(&self) {
        self.present_window();
    }

    fn has_window(&self) -> bool {
        self.app_handle.get_webview_window("main").is_some()
    }

    fn sync_tray(&self, visible: bool) {
        tray::sync_tray(&self.app_handle, visible);
    }
}

pub struct BackgroundState {
    mode: BackgroundMode,
    local: Arc<LocalServerController>,
    quit_approved: AtomicBool,
    quit_started: AtomicBool,
}

impl BackgroundState {
    pub fn new(
        app_handle: AppHandle,
        settings: Arc<Mutex<SettingsStore>>,
        local: Arc<LocalServerController>,
    ) -> Self {
        let deps = Arc::new(AppBackgroundDeps {
            app_handle,
            settings,
            local: local.clone(),
        });
        Self {
            mode: BackgroundMode::new(deps),
            local,
            quit_approved: AtomicBool::new(false),
            quit_started: AtomicBool::new(false),
        }
    }

    pub fn close_interceptor(&self) -> bool {
        self.mode.close_interceptor()
    }

    pub fn present_or_reopen(&self) {
        self.mode.present_or_reopen();
    }

    #[cfg(target_os = "macos")]
    pub fn handle_dock_reopen(&self) {
        self.mode.handle_dock_reopen();
    }

    pub fn sync_tray(&self) {
        self.mode.sync_tray();
    }

    pub fn local(&self) -> &Arc<LocalServerController> {
        &self.local
    }
}

pub fn present_or_reopen(app_handle: &AppHandle) {
    if let Some(state) = app_handle.try_state::<AppState>() {
        state.background.present_or_reopen();
    }
}

pub fn sync_tray(app_handle: &AppHandle) {
    if let Some(state) = app_handle.try_state::<AppState>() {
        state.background.sync_tray();
    }
}

pub fn handle_window_event(window: &Window, event: &WindowEvent) {
    let WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    if window.label() != "main" {
        return;
    }
    let Some(state) = window.app_handle().try_state::<AppState>() else {
        return;
    };
    if state.background.close_interceptor() {
        api.prevent_close();
    }
}

pub fn handle_run_event(app_handle: &AppHandle, event: &RunEvent) {
    #[cfg(target_os = "macos")]
    if matches!(event, RunEvent::Reopen { .. }) {
        if let Some(state) = app_handle.try_state::<AppState>() {
            state.background.handle_dock_reopen();
        }
        return;
    }
    let RunEvent::ExitRequested { api, .. } = event else {
        return;
    };
    let Some(state) = app_handle.try_state::<AppState>() else {
        return;
    };
    if state.shared.is_rebuilding_window() {
        api.prevent_exit();
        return;
    }
    if state.background.quit_approved.load(Ordering::SeqCst) {
        return;
    }
    if !state.local.is_active() {
        state.background.quit_approved.store(true, Ordering::SeqCst);
        return;
    }
    api.prevent_exit();
    if state.background.quit_started.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app_handle.clone();
    let background = state.background.clone();
    let local = background.local().clone();
    tauri::async_runtime::spawn(async move {
        local.stop_for_quit().await;
        background.quit_approved.store(true, Ordering::SeqCst);
        app.exit(0);
    });
}
