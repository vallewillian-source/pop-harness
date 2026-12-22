use crate::guards::{GuardContext, is_offline_failure_trigger};
use crate::local::types::{LocalServerState, LocalServerStatus};
use crate::locale::Locale;
use crate::probe::{ProbeErrorCode, ProbeResult, login_url_origin};
use crate::product::ProductProfile;
use crate::settings::{ServerKind, Settings, empty_settings};
use crate::url::{NormalizeServerInputResult, normalize_server_input};
use async_trait::async_trait;
use serde::Serialize;
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use tokio::sync::{Mutex, Notify};

pub const APP_ORIGIN: &str = "app://local";
pub const OFFLINE_RETRY_INTERVAL_MS: u64 = 10_000;
pub const REMOTE_LOAD_TIMEOUT_MS: u64 = 15_000;
pub const REMOTE_LOAD_FINISHED_GRACE_MS: u64 = 3_000;

pub fn offline_retry_interval_ms() -> u64 {
    OFFLINE_RETRY_INTERVAL_MS
}

pub fn initial_server_origin(
    profile: &ProductProfile,
    settings: &Settings,
    dev_origin: Option<&str>,
) -> Option<String> {
    if let Some(origin) = dev_origin {
        return Some(origin.to_string());
    }
    if profile.server.is_fixed() {
        return profile.server.fixed_url().map(str::to_string);
    }
    if settings.server_kind == Some(ServerKind::Local) {
        return None;
    }
    settings.server.clone()
}

pub fn remote_load_failed(ready: bool, elapsed_ms: u64, finished_age_ms: Option<u64>) -> bool {
    if ready {
        return false;
    }
    if elapsed_ms >= REMOTE_LOAD_TIMEOUT_MS {
        return true;
    }
    matches!(finished_age_ms, Some(age) if age >= REMOTE_LOAD_FINISHED_GRACE_MS)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppPage {
    Connect,
    Offline,
    Setup,
    LocalServer,
}

impl AppPage {
    pub fn file_name(self) -> &'static str {
        match self {
            Self::Connect => "connect.html",
            Self::Offline => "offline.html",
            Self::Setup => "setup.html",
            Self::LocalServer => "local-server.html",
        }
    }

    pub fn url(self, app_origin: &str) -> String {
        format!("{}/{}", app_origin.trim_end_matches('/'), self.file_name())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ShellMode {
    Starting,
    Setup,
    Connect,
    Local,
    Remote,
    Offline,
}

impl ShellMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Setup => "setup",
            Self::Connect => "connect",
            Self::Local => "local",
            Self::Remote => "remote",
            Self::Offline => "offline",
        }
    }
}

impl fmt::Display for ShellMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReturnTarget {
    Remote,
    Offline,
}

impl ReturnTarget {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Remote => "remote",
            Self::Offline => "offline",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CancelAction {
    Back,
    ChangeServer,
}

impl CancelAction {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "back" => Some(Self::Back),
            "change_server" => Some(Self::ChangeServer),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServerChoice {
    Local,
    Remote,
}

impl ServerChoice {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "local" => Some(Self::Local),
            "remote" => Some(Self::Remote),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SaveServerErrorCode {
    InvalidAddress,
    NotPromptMode,
    WriteFailed,
}

impl SaveServerErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidAddress => "invalid_address",
            Self::NotPromptMode => "not_prompt_mode",
            Self::WriteFailed => "write_failed",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SaveServerResult {
    Ok { origin: String },
    Err(SaveServerErrorCode),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RetryResult {
    Ok,
    Err(ProbeErrorCode),
}

impl RetryResult {
    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Ok)
    }

    pub fn code(&self) -> Option<ProbeErrorCode> {
        match self {
            Self::Ok => None,
            Self::Err(code) => Some(*code),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalViewState {
    pub enabled: bool,
    pub server_kind: Option<ServerKind>,
    pub origin: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerState {
    pub profile: ProductProfile,
    pub server: Option<String>,
    pub can_cancel: bool,
    pub locale: Locale,
    pub logo_data_url: Option<String>,
    pub local: LocalViewState,
}

pub trait ShellSettings: Send + Sync {
    fn load(&self) -> Result<Settings, String>;
    fn set_server(&self, server: Option<&str>) -> Result<Settings, String>;
    fn set_server_kind(&self, server_kind: Option<ServerKind>) -> Result<Settings, String>;
}

pub trait ShellSurface: Send + Sync {
    fn set_guard_context(&self, context: &GuardContext);
    fn load_local(&self, page: AppPage);
    fn load_remote(&self, url: &str);
    fn is_visible(&self) -> bool;
    fn is_minimized(&self) -> bool;
    fn is_destroyed(&self) -> bool;
}

#[async_trait]
pub trait ProbePort: Send + Sync {
    async fn probe(&self, origin: &str) -> ProbeResult;
}

#[async_trait]
pub trait LocalServerPort: Send + Sync {
    fn configured(&self) -> bool;
    fn is_active(&self) -> bool;
    fn local_origin(&self) -> Option<String>;
    async fn start(&self) -> Result<LocalServerState, String>;
    async fn stop(&self) -> Result<LocalServerState, String>;
}

#[derive(Clone, Debug)]
struct ProbeCandidate {
    origin: String,
    token: u64,
}

#[derive(Clone, Debug)]
struct ReturnState {
    mode: ShellMode,
    origin: Option<String>,
}

struct Inner {
    mode: ShellMode,
    settings: Settings,
    server_kind: Option<ServerKind>,
    saved_server: Option<String>,
    effective_origin: Option<String>,
    setup_return: Option<ReturnState>,
    local_page_return: Option<ReturnState>,
    login_origins: HashMap<String, Option<String>>,
    can_cancel: bool,
    return_target: Option<ReturnTarget>,
    last_offline_code: ProbeErrorCode,
    offline_timer_active: bool,
    probe_token: u64,
    test_token: u64,
    candidate: Option<ProbeCandidate>,
}

impl Inner {
    fn new() -> Self {
        Self {
            mode: ShellMode::Starting,
            settings: empty_settings(),
            server_kind: None,
            saved_server: None,
            effective_origin: None,
            setup_return: None,
            local_page_return: None,
            login_origins: HashMap::new(),
            can_cancel: false,
            return_target: None,
            last_offline_code: ProbeErrorCode::Unreachable,
            offline_timer_active: false,
            probe_token: 0,
            test_token: 0,
            candidate: None,
        }
    }

    fn invalidate_candidate(&mut self) {
        self.test_token += 1;
        self.candidate = None;
    }

    fn invalidate_probes(&mut self) {
        self.probe_token += 1;
        self.invalidate_candidate();
    }
}

pub struct ShellOptions {
    pub profile: ProductProfile,
    pub logo_data_url: Option<String>,
    pub locale: Locale,
    pub app_origin: Option<String>,
    pub local: Option<Arc<dyn LocalServerPort>>,
}

pub struct ShellController {
    profile: ProductProfile,
    logo_data_url: Option<String>,
    locale: Locale,
    app_origin: String,
    store: Arc<dyn ShellSettings>,
    surface: Arc<dyn ShellSurface>,
    probe: Arc<dyn ProbePort>,
    local: Option<Arc<dyn LocalServerPort>>,
    inner: Mutex<Inner>,
    start_notify: Notify,
}

impl ShellController {
    pub fn new(
        options: ShellOptions,
        store: Arc<dyn ShellSettings>,
        surface: Arc<dyn ShellSurface>,
        probe: Arc<dyn ProbePort>,
    ) -> Self {
        Self {
            profile: options.profile,
            logo_data_url: options.logo_data_url,
            locale: options.locale,
            app_origin: options.app_origin.unwrap_or_else(|| APP_ORIGIN.to_string()),
            store,
            surface,
            probe,
            local: options.local,
            inner: Mutex::new(Inner::new()),
            start_notify: Notify::new(),
        }
    }

    pub fn profile(&self) -> &ProductProfile {
        &self.profile
    }

    fn is_fixed(&self) -> bool {
        self.profile.server.is_fixed()
    }

    fn local_enabled(&self) -> bool {
        self.profile.server.local_enabled()
    }

    fn fixed_origin(&self) -> Option<String> {
        self.profile.server.fixed_url().map(|url| url.to_string())
    }

    fn guard_context_for(&self, inner: &Inner) -> GuardContext {
        let server_origin = inner.effective_origin.clone().or_else(|| {
            if self.is_fixed() {
                self.fixed_origin()
            } else {
                inner.saved_server.clone()
            }
        });
        let login_origin = server_origin
            .as_ref()
            .and_then(|origin| inner.login_origins.get(origin).cloned().flatten());
        GuardContext {
            server_origin,
            login_origin,
            app_origin: self.app_origin.clone(),
        }
    }

    fn push_guard(&self, inner: &Inner) {
        self.surface
            .set_guard_context(&self.guard_context_for(inner));
    }

    pub async fn guard_context(&self) -> GuardContext {
        let inner = self.inner.lock().await;
        self.guard_context_for(&inner)
    }

    pub async fn mode(&self) -> ShellMode {
        self.inner.lock().await.mode
    }

    pub async fn offline_timer_active(&self) -> bool {
        self.inner.lock().await.offline_timer_active
    }

    pub fn locale_value(&self) -> Locale {
        self.locale
    }

    pub async fn server_state(&self) -> ServerState {
        loop {
            let notified = self.start_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let inner = self.inner.lock().await;
                if inner.mode != ShellMode::Starting {
                    return self.server_state_from(&inner);
                }
            }
            notified.await;
        }
    }

    fn server_state_from(&self, inner: &Inner) -> ServerState {
        let fixed = self.is_fixed();
        let server = if fixed {
            self.fixed_origin()
        } else {
            inner.saved_server.clone()
        };
        let can_cancel = matches!(
            inner.mode,
            ShellMode::Connect | ShellMode::Setup | ShellMode::Local
        ) && inner.can_cancel;
        ServerState {
            profile: self.profile.clone(),
            server,
            can_cancel,
            locale: self.locale,
            logo_data_url: self.logo_data_url.clone(),
            local: LocalViewState {
                enabled: self.local_enabled(),
                server_kind: if fixed { None } else { inner.server_kind },
                origin: if fixed {
                    None
                } else {
                    self.local.as_ref().and_then(|local| local.local_origin())
                },
            },
        }
    }

    pub async fn start(&self) {
        self.start_inner().await;
        self.start_notify.notify_waiters();
    }

    async fn start_inner(&self) {
        let settings = match self.store.load() {
            Ok(settings) => settings,
            Err(_) => empty_settings(),
        };
        let fixed = self.is_fixed();
        let fixed_origin = self.fixed_origin();
        let local_enabled = self.local_enabled();
        let mut inner = self.inner.lock().await;
        inner.settings = settings.clone();
        inner.saved_server = if fixed { None } else { settings.server.clone() };
        inner.server_kind = if fixed { None } else { settings.server_kind };
        if fixed {
            let Some(origin) = fixed_origin else {
                self.enter_connect_locked(&mut inner, false, None);
                return;
            };
            inner.effective_origin = Some(origin.clone());
            drop(inner);
            let _ = self.attempt_probe(&origin, true).await;
            return;
        }
        if inner.server_kind == Some(ServerKind::Local) {
            let local = self.local.clone();
            if !local_enabled || local.is_none() {
                inner.effective_origin = None;
                self.enter_connect_locked(&mut inner, false, None);
                return;
            }
            if !local.as_ref().map(|l| l.configured()).unwrap_or(false) {
                self.enter_setup_locked(&mut inner);
                return;
            }
            drop(inner);
            self.start_local_and_connect().await;
            return;
        }
        if inner.saved_server.is_none() {
            inner.effective_origin = None;
            if local_enabled {
                self.enter_setup_locked(&mut inner);
            } else {
                self.enter_connect_locked(&mut inner, false, None);
            }
            return;
        }
        let saved = inner.saved_server.clone().unwrap_or_default();
        inner.effective_origin = Some(saved.clone());
        drop(inner);
        let _ = self.attempt_probe(&saved, true).await;
    }

    pub async fn resume(&self) {
        let mut inner = self.inner.lock().await;
        match inner.mode {
            ShellMode::Starting => {
                drop(inner);
                self.start().await;
            }
            ShellMode::Setup => {
                self.push_guard(&inner);
                self.surface.load_local(AppPage::Setup);
            }
            ShellMode::Local => {
                self.push_guard(&inner);
                self.surface.load_local(AppPage::LocalServer);
            }
            ShellMode::Connect => {
                self.push_guard(&inner);
                self.surface.load_local(AppPage::Connect);
            }
            ShellMode::Offline => {
                self.push_guard(&inner);
                self.surface.load_local(AppPage::Offline);
                self.start_offline_timer_locked(&mut inner);
            }
            ShellMode::Remote => {
                if let Some(origin) = inner.effective_origin.clone() {
                    self.push_guard(&inner);
                    self.surface.load_remote(&origin);
                }
            }
        }
    }

    pub async fn test_server(&self, input: &str) -> ProbeResult {
        let origin = match normalize_server_input(input) {
            NormalizeServerInputResult::Ok { origin, .. } => origin,
            NormalizeServerInputResult::Err(_) => {
                return ProbeResult::Err(ProbeErrorCode::InvalidAddress);
            }
        };
        let token = {
            let mut inner = self.inner.lock().await;
            inner.test_token += 1;
            let token = inner.test_token;
            inner.candidate = None;
            token
        };
        let result = self.probe.probe(&origin).await;
        let mut inner = self.inner.lock().await;
        if token != inner.test_token {
            return result;
        }
        match &result {
            ProbeResult::Ok(success) => {
                inner
                    .login_origins
                    .insert(origin.clone(), login_url_origin(&success.login_url));
                inner.candidate = Some(ProbeCandidate { origin, token });
            }
            ProbeResult::Err(_) => {
                inner.candidate = None;
            }
        }
        self.push_guard(&inner);
        result
    }

    pub async fn save_server(&self, origin: &str) -> SaveServerResult {
        let normalized = match normalize_server_input(origin) {
            NormalizeServerInputResult::Ok { origin, .. } => origin,
            NormalizeServerInputResult::Err(_) => {
                return SaveServerResult::Err(SaveServerErrorCode::InvalidAddress);
            }
        };
        if normalized != origin {
            return SaveServerResult::Err(SaveServerErrorCode::InvalidAddress);
        }
        if self.is_fixed() {
            return SaveServerResult::Err(SaveServerErrorCode::NotPromptMode);
        }
        let mut inner = self.inner.lock().await;
        if inner.mode != ShellMode::Connect {
            return SaveServerResult::Err(SaveServerErrorCode::InvalidAddress);
        }
        let valid_candidate = matches!(
            &inner.candidate,
            Some(candidate) if candidate.origin == origin && candidate.token == inner.test_token
        );
        if !valid_candidate {
            return SaveServerResult::Err(SaveServerErrorCode::InvalidAddress);
        }
        if self.store.set_server(Some(origin)).is_err() {
            return SaveServerResult::Err(SaveServerErrorCode::WriteFailed);
        }
        inner.saved_server = Some(origin.to_string());
        inner.server_kind = Some(ServerKind::Remote);
        self.enter_remote_locked(&mut inner, origin);
        SaveServerResult::Ok {
            origin: origin.to_string(),
        }
    }

    pub async fn cancel(&self, action: Option<CancelAction>) {
        let resolved = action.unwrap_or(CancelAction::Back);
        let mut inner = self.inner.lock().await;
        if resolved == CancelAction::Back {
            if inner.mode == ShellMode::Setup
                && let Some(target) = inner.setup_return.take()
            {
                self.restore_return_locked(&mut inner, target.mode, target.origin);
                return;
            }
            if inner.mode == ShellMode::Local
                && let Some(target) = inner.local_page_return.take()
            {
                self.restore_return_locked(&mut inner, target.mode, target.origin);
                return;
            }
        }
        if resolved == CancelAction::ChangeServer {
            if self.is_fixed() {
                return;
            }
            if inner.saved_server.is_none() {
                return;
            }
            if inner.mode == ShellMode::Connect {
                return;
            }
            let target = if inner.mode == ShellMode::Offline {
                ReturnTarget::Offline
            } else {
                ReturnTarget::Remote
            };
            self.enter_connect_locked(&mut inner, true, Some(target));
            return;
        }
        if inner.mode != ShellMode::Connect || !inner.can_cancel || inner.return_target.is_none() {
            return;
        }
        let target = inner.return_target.take().unwrap_or(ReturnTarget::Remote);
        inner.can_cancel = false;
        match target {
            ReturnTarget::Remote => {
                let origin = if self.is_fixed() {
                    self.fixed_origin()
                } else {
                    inner
                        .saved_server
                        .clone()
                        .or_else(|| inner.effective_origin.clone())
                };
                if let Some(origin) = origin {
                    self.enter_remote_locked(&mut inner, &origin);
                }
            }
            ReturnTarget::Offline => {
                let origin = inner.effective_origin.clone().or_else(|| {
                    if self.is_fixed() {
                        self.fixed_origin()
                    } else {
                        inner.saved_server.clone()
                    }
                });
                if let Some(origin) = origin {
                    let code = inner.last_offline_code;
                    self.enter_offline_locked(&mut inner, &origin, code);
                }
            }
        }
    }

    pub async fn open_connect_from_menu(&self) {
        if self.is_fixed() {
            return;
        }
        let mut inner = self.inner.lock().await;
        if inner.mode == ShellMode::Connect || inner.mode == ShellMode::Starting {
            return;
        }
        let origin = inner
            .saved_server
            .clone()
            .or_else(|| inner.effective_origin.clone());
        if origin.is_none() {
            return;
        }
        let target = if inner.mode == ShellMode::Offline {
            ReturnTarget::Offline
        } else {
            ReturnTarget::Remote
        };
        self.enter_connect_locked(&mut inner, true, Some(target));
    }

    pub async fn open_change_server_from_menu(&self) {
        if self.is_fixed() {
            return;
        }
        if self.local_enabled() {
            self.open_choice_from_menu().await;
            return;
        }
        self.open_connect_from_menu().await;
    }

    pub async fn open_choice_from_menu(&self) {
        if self.is_fixed() || !self.local_enabled() {
            return;
        }
        let mut inner = self.inner.lock().await;
        if inner.mode == ShellMode::Starting || inner.mode == ShellMode::Setup {
            return;
        }
        let origin = inner
            .effective_origin
            .clone()
            .or_else(|| inner.saved_server.clone())
            .or_else(|| self.local.as_ref().and_then(|local| local.local_origin()));
        if matches!(
            inner.mode,
            ShellMode::Remote | ShellMode::Offline | ShellMode::Connect
        ) {
            inner.setup_return = Some(ReturnState {
                mode: inner.mode,
                origin,
            });
        } else {
            inner.setup_return = None;
        }
        self.show_setup_page_locked(&mut inner);
    }

    pub async fn back_to_choice(&self) {
        if self.is_fixed() || !self.local_enabled() {
            return;
        }
        let mut inner = self.inner.lock().await;
        if inner.mode != ShellMode::Connect {
            return;
        }
        self.enter_setup_locked(&mut inner);
    }

    pub async fn open_local_from_menu(&self) {
        if self.is_fixed() || !self.local_enabled() {
            return;
        }
        let mut inner = self.inner.lock().await;
        if inner.mode == ShellMode::Starting || inner.mode == ShellMode::Local {
            return;
        }
        let origin = inner
            .effective_origin
            .clone()
            .or_else(|| inner.saved_server.clone())
            .or_else(|| self.local.as_ref().and_then(|local| local.local_origin()));
        let return_mode = match inner.mode {
            ShellMode::Remote | ShellMode::Offline | ShellMode::Connect | ShellMode::Setup => {
                inner.mode
            }
            _ => ShellMode::Connect,
        };
        inner.local_page_return = Some(ReturnState {
            mode: return_mode,
            origin,
        });
        self.show_local_page_locked(&mut inner);
    }

    pub async fn choose(&self, choice: ServerChoice) {
        if self.is_fixed() {
            return;
        }
        match choice {
            ServerChoice::Local => {
                let Some(local) = self.local.clone() else {
                    return;
                };
                if !self.local_enabled() {
                    return;
                }
                {
                    let mut inner = self.inner.lock().await;
                    if inner.mode == ShellMode::Offline
                        && inner.server_kind == Some(ServerKind::Local)
                    {
                        self.open_local_from_offline_locked(&mut inner);
                        return;
                    }
                }
                if self.store.set_server_kind(Some(ServerKind::Local)).is_err() {
                    return;
                }
                let configured = local.configured();
                {
                    let mut inner = self.inner.lock().await;
                    inner.server_kind = Some(ServerKind::Local);
                    inner.saved_server = None;
                    inner.effective_origin = None;
                    inner.setup_return = None;
                    if configured {
                        drop(inner);
                        self.start_local_and_connect().await;
                        return;
                    }
                    self.enter_setup_locked(&mut inner);
                }
            }
            ServerChoice::Remote => {
                let was_local = self.inner.lock().await.server_kind == Some(ServerKind::Local);
                if let Some(local) = self.local.clone()
                    && (was_local || local.is_active())
                {
                    let _ = local.stop().await;
                }
                let mut inner = self.inner.lock().await;
                if was_local {
                    if self.store.set_server_kind(None).is_err() {
                        return;
                    }
                    inner.server_kind = None;
                    inner.saved_server = None;
                    inner.effective_origin = None;
                    inner.setup_return = None;
                    self.enter_connect_locked(&mut inner, false, None);
                    return;
                }
                inner.setup_return = None;
                if inner.saved_server.is_some() {
                    self.enter_connect_locked(&mut inner, true, Some(ReturnTarget::Remote));
                    return;
                }
                inner.effective_origin = None;
                self.enter_connect_locked(&mut inner, false, None);
            }
        }
    }

    async fn start_local_and_connect(&self) {
        let Some(local) = self.local.clone() else {
            let mut inner = self.inner.lock().await;
            inner.effective_origin = None;
            self.enter_setup_locked(&mut inner);
            return;
        };
        let started = local.start().await;
        let origin = match started {
            Ok(state) if state.status == LocalServerStatus::Running && state.port.is_some() => {
                state.port.map(|port| format!("http://127.0.0.1:{port}"))
            }
            _ => None,
        };
        let Some(origin) = origin else {
            let fallback = local.local_origin();
            let mut inner = self.inner.lock().await;
            inner.effective_origin = fallback.clone();
            match fallback {
                Some(origin) => {
                    self.enter_offline_locked(&mut inner, &origin, ProbeErrorCode::Unreachable)
                }
                None => self.enter_setup_locked(&mut inner),
            }
            return;
        };
        {
            let mut inner = self.inner.lock().await;
            inner.effective_origin = Some(origin.clone());
        }
        let _ = self.attempt_probe(&origin, true).await;
    }

    pub async fn retry(&self) -> RetryResult {
        let origin = {
            let inner = self.inner.lock().await;
            if inner.mode != ShellMode::Offline {
                return RetryResult::Err(ProbeErrorCode::InvalidAddress);
            }
            match inner.effective_origin.clone() {
                Some(origin) => origin,
                None => return RetryResult::Err(ProbeErrorCode::InvalidAddress),
            }
        };
        let result = self.attempt_probe(&origin, false).await;
        if result.is_ok() {
            RetryResult::Ok
        } else {
            RetryResult::Err(result.code().unwrap_or(ProbeErrorCode::Unreachable))
        }
    }

    pub async fn handle_remote_fail_load(&self, error_code: i32, is_main_frame: bool) {
        if !is_offline_failure_trigger(error_code, is_main_frame) {
            return;
        }
        if self.surface.is_destroyed() {
            return;
        }
        let mut inner = self.inner.lock().await;
        if inner.mode != ShellMode::Remote {
            return;
        }
        let Some(origin) = inner.effective_origin.clone() else {
            return;
        };
        self.enter_offline_locked(&mut inner, &origin, ProbeErrorCode::Unreachable);
    }

    pub async fn handle_window_closed(&self) {
        let mut inner = self.inner.lock().await;
        self.stop_offline_timer_locked(&mut inner);
        inner.invalidate_probes();
    }

    pub async fn dispose(&self) {
        let mut inner = self.inner.lock().await;
        self.stop_offline_timer_locked(&mut inner);
        inner.invalidate_probes();
    }

    pub async fn auto_retry(&self) {
        let mode = {
            let mut inner = self.inner.lock().await;
            if inner.mode != ShellMode::Offline {
                self.stop_offline_timer_locked(&mut inner);
                return;
            }
            inner.mode
        };
        if mode != ShellMode::Offline {
            return;
        }
        if self.surface.is_destroyed() || !self.surface.is_visible() || self.surface.is_minimized()
        {
            return;
        }
        let _ = self.retry().await;
    }

    async fn attempt_probe(&self, origin: &str, reload_offline_on_failure: bool) -> ProbeResult {
        let token = {
            let mut inner = self.inner.lock().await;
            inner.probe_token += 1;
            let token = inner.probe_token;
            inner.invalidate_candidate();
            token
        };
        let result = self.probe.probe(origin).await;
        let mut inner = self.inner.lock().await;
        if token != inner.probe_token {
            return result;
        }
        match &result {
            ProbeResult::Ok(success) => {
                inner
                    .login_origins
                    .insert(origin.to_string(), login_url_origin(&success.login_url));
                self.enter_remote_locked(&mut inner, origin);
            }
            ProbeResult::Err(code) => {
                inner.effective_origin = Some(origin.to_string());
                if inner.mode == ShellMode::Offline && !reload_offline_on_failure {
                    inner.last_offline_code = *code;
                } else {
                    self.enter_offline_locked(&mut inner, origin, *code);
                }
            }
        }
        result
    }

    fn enter_remote_locked(&self, inner: &mut Inner, origin: &str) {
        inner.effective_origin = Some(origin.to_string());
        inner.mode = ShellMode::Remote;
        inner.invalidate_probes();
        self.stop_offline_timer_locked(inner);
        inner.can_cancel = false;
        inner.return_target = None;
        inner.setup_return = None;
        inner.local_page_return = None;
        inner.last_offline_code = ProbeErrorCode::Unreachable;
        self.push_guard(inner);
        self.surface.load_remote(origin);
    }

    fn enter_connect_locked(
        &self,
        inner: &mut Inner,
        can_cancel: bool,
        return_target: Option<ReturnTarget>,
    ) {
        inner.mode = ShellMode::Connect;
        inner.can_cancel = can_cancel;
        inner.return_target = return_target;
        inner.setup_return = None;
        inner.local_page_return = None;
        inner.invalidate_probes();
        self.stop_offline_timer_locked(inner);
        self.push_guard(inner);
        self.surface.load_local(AppPage::Connect);
    }

    fn enter_offline_locked(&self, inner: &mut Inner, origin: &str, code: ProbeErrorCode) {
        inner.effective_origin = Some(origin.to_string());
        inner.mode = ShellMode::Offline;
        inner.last_offline_code = code;
        inner.can_cancel = false;
        inner.return_target = None;
        inner.setup_return = None;
        inner.local_page_return = None;
        inner.invalidate_probes();
        self.push_guard(inner);
        self.surface.load_local(AppPage::Offline);
        self.start_offline_timer_locked(inner);
    }

    fn enter_setup_locked(&self, inner: &mut Inner) {
        inner.setup_return = None;
        self.show_setup_page_locked(inner);
    }

    fn show_setup_page_locked(&self, inner: &mut Inner) {
        inner.mode = ShellMode::Setup;
        inner.can_cancel = inner.setup_return.is_some();
        inner.return_target = None;
        inner.local_page_return = None;
        inner.invalidate_probes();
        self.stop_offline_timer_locked(inner);
        self.push_guard(inner);
        self.surface.load_local(AppPage::Setup);
    }

    fn show_local_page_locked(&self, inner: &mut Inner) {
        inner.mode = ShellMode::Local;
        inner.can_cancel = inner.local_page_return.is_some();
        inner.return_target = None;
        inner.invalidate_probes();
        self.stop_offline_timer_locked(inner);
        self.push_guard(inner);
        self.surface.load_local(AppPage::LocalServer);
    }

    fn restore_return_locked(&self, inner: &mut Inner, mode: ShellMode, origin: Option<String>) {
        match mode {
            ShellMode::Remote => match origin {
                Some(origin) => self.enter_remote_locked(inner, &origin),
                None => self.enter_connect_locked(inner, false, None),
            },
            ShellMode::Offline => match origin {
                Some(origin) => {
                    let code = inner.last_offline_code;
                    self.enter_offline_locked(inner, &origin, code);
                }
                None => self.enter_connect_locked(inner, false, None),
            },
            ShellMode::Setup => {
                inner.mode = ShellMode::Setup;
                inner.can_cancel = inner.setup_return.is_some();
                inner.return_target = None;
                inner.local_page_return = None;
                inner.invalidate_probes();
                self.stop_offline_timer_locked(inner);
                self.push_guard(inner);
                self.surface.load_local(AppPage::Setup);
            }
            _ => self.enter_connect_locked(inner, false, None),
        }
    }

    fn open_local_from_offline_locked(&self, inner: &mut Inner) {
        inner.local_page_return = Some(ReturnState {
            mode: ShellMode::Offline,
            origin: inner.effective_origin.clone(),
        });
        self.show_local_page_locked(inner);
    }

    fn start_offline_timer_locked(&self, inner: &mut Inner) {
        self.stop_offline_timer_locked(inner);
        inner.offline_timer_active = true;
    }

    fn stop_offline_timer_locked(&self, inner: &mut Inner) {
        inner.offline_timer_active = false;
    }
}
