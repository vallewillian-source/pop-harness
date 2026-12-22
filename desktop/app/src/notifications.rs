use crate::shell_glue::Shared;
use poph_desktop_tauri_core::notifications::{
    ConsoleNotificationDeps, ConsoleNotifications, FAKE_NOTIFIER_ENV, FakeNotificationBackend,
    NotificationBackend, NotificationPlatform, create_fake_notification_backend,
    resolve_fake_notifier_log_path, resolve_notification_icon,
};
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{Emitter, EventTarget, Manager, State};

pub const CONSOLE_HOST_ACTIVATE_EVENT: &str = "console-host-activate";

pub struct NotificationState {
    pub shared: Arc<Shared>,
    pub manager: Arc<ConsoleNotifications>,
    pub fake_backend: Option<Arc<FakeNotificationBackend>>,
}

pub fn init(
    app_handle: &tauri::AppHandle,
    shared: Arc<Shared>,
    profile_dir: &Path,
    product_name: &str,
    argv: &[String],
    is_packaged: bool,
) {
    let icon_path = resolve_notification_icon(profile_dir);
    let debug_build = cfg!(debug_assertions);
    let packaged_release = tauri::utils::platform::bundle_type().is_some();
    let env_value = std::env::var(FAKE_NOTIFIER_ENV).ok();
    let fake_log = resolve_fake_notifier_log_path(
        env_value.as_deref(),
        is_packaged,
        argv,
        debug_build,
        packaged_release,
    );
    let mut fake_backend: Option<Arc<FakeNotificationBackend>> = None;
    let backend: Arc<dyn NotificationBackend> = match fake_log {
        Some(path) => match create_fake_notification_backend(&path) {
            Ok(fake) => {
                fake_backend = Some(fake.clone());
                let handle: Arc<dyn NotificationBackend> = fake;
                handle
            }
            Err(_) => Arc::new(NativeNotifier::new(product_name.to_string())),
        },
        None => Arc::new(NativeNotifier::new(product_name.to_string())),
    };
    if fake_backend.is_some() {
        shared.set_smoke_notifier(true);
    }
    let shared_origin = shared.clone();
    let shared_url = shared.clone();
    let shared_present = shared.clone();
    let shared_focus = shared.clone();
    let shared_flash = shared.clone();
    let shared_activate = shared.clone();
    let manager = Arc::new(ConsoleNotifications::new(ConsoleNotificationDeps {
        backend,
        get_server_origin: Box::new(move || shared_origin.guard_context().server_origin),
        get_sender_url: Box::new(move |label| {
            let webview = shared_url.app_handle().get_webview_window(label)?;
            webview.url().ok().map(|url| url.to_string())
        }),
        present_window: Box::new(move || present_main_window(&shared_present)),
        focus_app: Box::new(move || focus_main_app(&shared_focus)),
        flash_window: Box::new(move || flash_main_window(&shared_flash)),
        send_activate: Box::new(move |sender, path| {
            let _ = shared_activate.app_handle().emit_to(
                EventTarget::webview(sender),
                CONSOLE_HOST_ACTIVATE_EVENT,
                path,
            );
        }),
        platform: current_platform(),
        icon_path,
        now_ms: Box::new(now_ms),
    }));
    if let Some(window) = shared.main_window() {
        let label = window.label().to_string();
        let manager_destroy = manager.clone();
        window.on_window_event(move |event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                manager_destroy.drop_sender(&label);
            }
        });
    }
    app_handle.manage(NotificationState {
        shared,
        manager,
        fake_backend,
    });
}

fn present_main_window(shared: &Shared) {
    let Some(window) = shared.main_window() else {
        return;
    };
    #[cfg(target_os = "macos")]
    {
        let _ = shared.app_handle().show();
    }
    if window.is_minimized().unwrap_or(false) {
        let _ = window.unminimize();
    }
    let _ = window.show();
    let _ = window.set_focus();
}

fn focus_main_app(shared: &Shared) {
    present_main_window(shared);
}

fn flash_main_window(shared: &Shared) {
    present_main_window(shared);
    #[cfg(target_os = "windows")]
    if let Some(window) = shared.main_window() {
        let _ = window.request_user_attention(Some(tauri::UserAttentionType::Informational));
    }
    #[cfg(not(target_os = "windows"))]
    let _ = shared;
}

fn current_platform() -> NotificationPlatform {
    #[cfg(target_os = "macos")]
    {
        NotificationPlatform::MacOs
    }
    #[cfg(target_os = "windows")]
    {
        NotificationPlatform::Windows
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        NotificationPlatform::Linux
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

#[tauri::command]
pub async fn smoke_notify_click(
    webview: tauri::Webview,
    state: State<'_, NotificationState>,
    tag: String,
) -> Result<bool, String> {
    let shared = state.shared.clone();
    if !crate::console_host::is_trusted_server_webview(&webview, &shared) {
        return Err(crate::ipc_desktop::untrusted_sender_error());
    }
    let Some(fake) = state.fake_backend.clone() else {
        return Err("Fake notifier is not available".to_string());
    };
    tauri::async_runtime::spawn_blocking(move || fake.click(&tag))
        .await
        .map_err(|error| error.to_string())
}

struct Listeners {
    click: Vec<Box<dyn Fn() + Send + Sync>>,
    close: Vec<Box<dyn Fn() + Send + Sync>>,
    failed: Vec<Box<dyn Fn() + Send + Sync>>,
}

impl Listeners {
    fn new() -> Self {
        Self {
            click: Vec::new(),
            close: Vec::new(),
            failed: Vec::new(),
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn dispatch_response(
    listeners: &Arc<std::sync::Mutex<Listeners>>,
    response: &notify_rust::NotificationResponse,
) {
    let (click, close) = {
        let mut guard = listeners.lock().unwrap();
        match response {
            notify_rust::NotificationResponse::Default => {
                (std::mem::take(&mut guard.click), Vec::new())
            }
            notify_rust::NotificationResponse::Action(name) if name == "default" => {
                (std::mem::take(&mut guard.click), Vec::new())
            }
            notify_rust::NotificationResponse::Closed(_) => {
                (Vec::new(), std::mem::take(&mut guard.close))
            }
            _ => (Vec::new(), Vec::new()),
        }
    };
    for callback in click {
        callback();
    }
    for callback in close {
        callback();
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod native {
    use super::Listeners;
    use poph_desktop_tauri_core::notifications::{
        NativeNotification, NativeNotificationOptions, NotificationBackend,
    };
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use tauri::async_runtime;

    pub struct NativeNotifier {
        app_name: String,
    }

    impl NativeNotifier {
        pub fn new(app_name: String) -> Self {
            Self { app_name }
        }
    }

    impl NotificationBackend for NativeNotifier {
        fn is_supported(&self) -> bool {
            notify_rust::get_server_information().is_ok()
        }

        fn create(
            &self,
            options: NativeNotificationOptions,
        ) -> Result<Arc<dyn NativeNotification>, String> {
            let notification: Arc<dyn NativeNotification> = Arc::new(
                NativeNotificationHandle::new(self.app_name.clone(), options),
            );
            Ok(notification)
        }
    }

    struct NativeNotificationHandle {
        app_name: String,
        options: NativeNotificationOptions,
        listeners: Arc<Mutex<Listeners>>,
        handle: Mutex<Option<Arc<notify_rust::NotificationHandle>>>,
        wait_task: Mutex<Option<async_runtime::JoinHandle<()>>>,
        shown: AtomicBool,
        closed: AtomicBool,
    }

    impl NativeNotificationHandle {
        fn new(app_name: String, options: NativeNotificationOptions) -> Self {
            Self {
                app_name,
                options,
                listeners: Arc::new(Mutex::new(Listeners::new())),
                handle: Mutex::new(None),
                wait_task: Mutex::new(None),
                shown: AtomicBool::new(false),
                closed: AtomicBool::new(false),
            }
        }
    }

    impl NativeNotification for NativeNotificationHandle {
        fn on_click(&self, listener: Box<dyn Fn() + Send + Sync>) {
            self.listeners.lock().unwrap().click.push(listener);
        }

        fn on_close(&self, listener: Box<dyn Fn() + Send + Sync>) {
            self.listeners.lock().unwrap().close.push(listener);
        }

        fn on_failed(&self, listener: Box<dyn Fn() + Send + Sync>) {
            self.listeners.lock().unwrap().failed.push(listener);
        }

        fn show(&self) -> Result<(), String> {
            if self.shown.load(Ordering::SeqCst) || self.closed.load(Ordering::SeqCst) {
                return Ok(());
            }
            let mut builder = notify_rust::Notification::new();
            builder
                .summary(&self.options.title)
                .body(&self.options.body)
                .appname(&self.app_name)
                .action("default", "Open");
            if let Some(icon) = self.options.icon.as_deref() {
                builder.icon(icon);
            }
            if self.options.silent {
                builder.hint(notify_rust::Hint::SuppressSound(true));
            }
            let handle = builder.show().map_err(|error| error.to_string())?;
            let handle = Arc::new(handle);
            self.shown.store(true, Ordering::SeqCst);
            *self.handle.lock().unwrap() = Some(handle.clone());
            let wait_listeners = self.listeners.clone();
            let task = async_runtime::spawn(async move {
                let mut handled = false;
                handle
                    .wait_for_action_async(|response| {
                        handled = true;
                        dispatch_response_from_async(&wait_listeners, response);
                    })
                    .await;
                if !handled {
                    let failed = {
                        let mut listeners = wait_listeners.lock().unwrap();
                        std::mem::take(&mut listeners.failed)
                    };
                    for callback in failed {
                        callback();
                    }
                }
            });
            *self.wait_task.lock().unwrap() = Some(task);
            Ok(())
        }

        fn close(&self) {
            if self.closed.swap(true, Ordering::SeqCst) {
                return;
            }
            if let Some(task) = self.wait_task.lock().unwrap().take() {
                task.abort();
            }
            let handle = self.handle.lock().unwrap().take();
            if let Some(handle) = handle {
                async_runtime::spawn(async move {
                    handle.close_async().await;
                });
            }
        }
    }

    fn dispatch_response_from_async(
        listeners: &Mutex<Listeners>,
        response: &notify_rust::NotificationResponse,
    ) {
        let (click, close) = {
            let mut guard = listeners.lock().unwrap();
            match response {
                notify_rust::NotificationResponse::Default => {
                    (std::mem::take(&mut guard.click), Vec::new())
                }
                notify_rust::NotificationResponse::Action(name) if name == "default" => {
                    (std::mem::take(&mut guard.click), Vec::new())
                }
                notify_rust::NotificationResponse::Closed(_) => {
                    (Vec::new(), std::mem::take(&mut guard.close))
                }
                _ => (Vec::new(), Vec::new()),
            }
        };
        for callback in click {
            callback();
        }
        for callback in close {
            callback();
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod native_desktop {
    use super::{Listeners, dispatch_response};
    use poph_desktop_tauri_core::notifications::{
        NativeNotification, NativeNotificationOptions, NotificationBackend,
    };
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    pub struct NativeNotifier {
        app_name: String,
    }

    impl NativeNotifier {
        pub fn new(app_name: String) -> Self {
            Self { app_name }
        }
    }

    impl NotificationBackend for NativeNotifier {
        fn is_supported(&self) -> bool {
            true
        }

        fn create(
            &self,
            options: NativeNotificationOptions,
        ) -> Result<Arc<dyn NativeNotification>, String> {
            let notification: Arc<dyn NativeNotification> = Arc::new(
                DesktopNotificationHandle::new(self.app_name.clone(), options),
            );
            Ok(notification)
        }
    }

    struct DesktopNotificationHandle {
        app_name: String,
        options: NativeNotificationOptions,
        listeners: Arc<Mutex<Listeners>>,
        shown: AtomicBool,
        closed: Arc<AtomicBool>,
    }

    impl DesktopNotificationHandle {
        fn new(app_name: String, options: NativeNotificationOptions) -> Self {
            Self {
                app_name,
                options,
                listeners: Arc::new(Mutex::new(Listeners::new())),
                shown: AtomicBool::new(false),
                closed: Arc::new(AtomicBool::new(false)),
            }
        }
    }

    impl NativeNotification for DesktopNotificationHandle {
        fn on_click(&self, listener: Box<dyn Fn() + Send + Sync>) {
            self.listeners.lock().unwrap().click.push(listener);
        }

        fn on_close(&self, listener: Box<dyn Fn() + Send + Sync>) {
            self.listeners.lock().unwrap().close.push(listener);
        }

        fn on_failed(&self, listener: Box<dyn Fn() + Send + Sync>) {
            self.listeners.lock().unwrap().failed.push(listener);
        }

        fn show(&self) -> Result<(), String> {
            if self.shown.load(Ordering::SeqCst) || self.closed.load(Ordering::SeqCst) {
                return Ok(());
            }
            let mut builder = notify_rust::Notification::new();
            builder
                .summary(&self.options.title)
                .body(&self.options.body)
                .appname(&self.app_name)
                .action("default", "Open");
            if let Some(icon) = self.options.icon.as_deref() {
                builder.icon(icon);
            }
            if self.options.silent {
                builder.hint(notify_rust::Hint::SuppressSound(true));
            }
            let handle = builder.show().map_err(|error| error.to_string())?;
            self.shown.store(true, Ordering::SeqCst);
            let listeners = self.listeners.clone();
            let closed = self.closed.clone();
            std::thread::spawn(move || {
                if closed.load(Ordering::SeqCst) {
                    return;
                }
                let mut handled = false;
                let result = handle.wait_for_response(|response| {
                    handled = true;
                    if !closed.load(Ordering::SeqCst) {
                        dispatch_response(&listeners, response);
                    }
                });
                if result.is_err() || !handled {
                    if !closed.load(Ordering::SeqCst) {
                        let failed = {
                            let mut guard = listeners.lock().unwrap();
                            std::mem::take(&mut guard.failed)
                        };
                        for callback in failed {
                            callback();
                        }
                    }
                }
            });
            Ok(())
        }

        fn close(&self) {
            if self.closed.swap(true, Ordering::SeqCst) {
                return;
            }
            let mut guard = self.listeners.lock().unwrap();
            guard.click.clear();
            guard.close.clear();
            guard.failed.clear();
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
use native::NativeNotifier;

#[cfg(any(target_os = "macos", target_os = "windows"))]
use native_desktop::NativeNotifier;

#[cfg(not(any(
    all(unix, not(target_os = "macos")),
    target_os = "macos",
    target_os = "windows"
)))]
struct NativeNotifier;

#[cfg(not(any(
    all(unix, not(target_os = "macos")),
    target_os = "macos",
    target_os = "windows"
)))]
impl NativeNotifier {
    fn new(_app_name: String) -> Self {
        Self
    }
}

#[cfg(not(any(
    all(unix, not(target_os = "macos")),
    target_os = "macos",
    target_os = "windows"
)))]
impl NotificationBackend for NativeNotifier {
    fn is_supported(&self) -> bool {
        false
    }

    fn create(
        &self,
        _options: poph_desktop_tauri_core::notifications::NativeNotificationOptions,
    ) -> Result<Arc<dyn poph_desktop_tauri_core::notifications::NativeNotification>, String> {
        Err("Native notifications are not supported on this platform".to_string())
    }
}
