use crate::shell_glue::Shared;
#[cfg(not(target_os = "linux"))]
use crate::shell_glue::{BRIDGE_BUNDLE, render_bridge_init_script};
use crate::window_state;
use poph_desktop_tauri_core::geometry::{WINDOW_MIN_HEIGHT, WINDOW_MIN_WIDTH};
use poph_desktop_tauri_core::guards::{
    LOCAL_CONTENTS_POLICY, NavigationDecision, REMOTE_CONTENTS_POLICY, WindowOpenDecision,
    decide_navigation, decide_window_open,
};
use poph_desktop_tauri_core::product::ProductProfile;
use poph_desktop_tauri_core::settings::Settings;
#[cfg(not(target_os = "linux"))]
use poph_desktop_tauri_core::settings::{SettingsStore, empty_settings};
use poph_desktop_tauri_core::shell::ShellController;
use std::path::PathBuf;
use std::sync::Arc;
#[cfg(not(target_os = "linux"))]
use std::sync::Mutex;
use tauri::webview::{NewWindowFeatures, NewWindowResponse};
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Wry};

pub fn create_main_window(
    app: &AppHandle,
    shared: &Arc<Shared>,
    settings: &Settings,
    webview_data_dir: Option<PathBuf>,
    dev_url: Option<Url>,
    product_name: String,
    initialization_script: Option<&str>,
) -> tauri::Result<WebviewWindow> {
    let (bounds, _saved_maximized) = window_state::initial_geometry_for_app(app, settings);
    let initial_url = match dev_url {
        Some(url) => WebviewUrl::External(url),
        None => WebviewUrl::App(PathBuf::from("connect.html")),
    };
    let navigation_shared = shared.clone();
    let new_window_shared = shared.clone();
    let app_handle = shared.app_handle().clone();
    let mut builder = WebviewWindowBuilder::new(app, &shared.window_label, initial_url)
        .title(product_name)
        .position(bounds.x, bounds.y)
        .inner_size(bounds.width, bounds.height)
        .min_inner_size(WINDOW_MIN_WIDTH, WINDOW_MIN_HEIGHT)
        .on_navigation(move |url| navigation_allowed(&navigation_shared, url))
        .on_new_window(move |url, features| {
            handle_new_window(&app_handle, &new_window_shared, url, features)
        })
        .on_document_title_changed(|window, title| {
            crate::title::handle_title_changed(window, title);
        })
        .on_download(crate::downloads::handle_download);
    if let Some(directory) = webview_data_dir {
        builder = builder.data_directory(directory);
    }
    if let Some(script) = initialization_script {
        builder = builder.initialization_script(script.to_string());
    }
    builder.build()
}

#[cfg(not(target_os = "linux"))]
pub fn rebuild_main_window(
    app_handle: &AppHandle,
    shared: &Arc<Shared>,
    shell: &Arc<ShellController>,
    profile: &ProductProfile,
    settings: &Arc<Mutex<SettingsStore>>,
    webview_data_dir: Option<PathBuf>,
    dev_url: Option<Url>,
    product_name: &str,
    bridge_origin: Option<&str>,
) -> Option<WebviewWindow> {
    let current_settings = settings
        .lock()
        .map(|mut store| store.load())
        .unwrap_or_else(|_| empty_settings());
    let was_visible = shared
        .main_window()
        .and_then(|window| window.is_visible().ok())
        .unwrap_or(true);
    shared.set_rebuilding_window(true);
    if let Some(window) = shared.main_window() {
        let _ = window.destroy();
    }
    for _ in 0..200 {
        if shared.main_window().is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let script = render_bridge_init_script(bridge_origin, BRIDGE_BUNDLE);
    let created = create_main_window(
        app_handle,
        shared,
        &current_settings,
        webview_data_dir,
        dev_url,
        product_name.to_string(),
        Some(&script),
    );
    shared.set_rebuilding_window(false);
    let window = created.ok()?;
    if !was_visible {
        let _ = window.hide();
    }
    window_state::attach(&window, settings.clone());
    initialize_webview(&window, shared, shell, profile);
    Some(window)
}

pub fn navigation_allowed(shared: &Arc<Shared>, url: &Url) -> bool {
    let state = shared.guard_state();
    let policy = if state.local_contents {
        LOCAL_CONTENTS_POLICY
    } else {
        REMOTE_CONTENTS_POLICY
    };
    let decision = decide_navigation(url.as_str(), true, &state.context, policy);
    match decision {
        NavigationDecision::Allow { .. } => true,
        NavigationDecision::External { url, .. } => {
            shared.open_external(&url);
            false
        }
        NavigationDecision::Deny { .. } => false,
    }
}

fn handle_new_window(
    app_handle: &AppHandle,
    shared: &Arc<Shared>,
    url: Url,
    features: NewWindowFeatures,
) -> NewWindowResponse<Wry> {
    let state = shared.guard_state();
    let opener_url = app_handle
        .get_webview_window(&shared.window_label)
        .and_then(|window| window.url().ok())
        .map(|value| value.to_string());
    let decision = decide_window_open(url.as_str(), &state.context, opener_url.as_deref());
    match decision {
        WindowOpenDecision::Allow { .. } => {
            let label = format!("window-{}", shared.next_child_id());
            let child_shared = shared.clone();
            let builder = WebviewWindowBuilder::new(app_handle, &label, WebviewUrl::External(url))
                .window_features(features)
                .title("")
                .on_navigation(move |target| navigation_allowed(&child_shared, target))
                .on_document_title_changed(|window, title| {
                    crate::title::handle_title_changed(window, title);
                });
            match builder.build() {
                Ok(window) => NewWindowResponse::Create { window },
                Err(_) => NewWindowResponse::Deny,
            }
        }
        WindowOpenDecision::External { url, .. } => {
            shared.open_external(&url);
            NewWindowResponse::Deny
        }
        WindowOpenDecision::Deny { .. } => NewWindowResponse::Deny,
    }
}

#[cfg(target_os = "linux")]
pub fn initialize_webview(
    window: &WebviewWindow,
    shared: &Arc<Shared>,
    shell: &Arc<ShellController>,
    profile: &ProductProfile,
) {
    let suffix = format!(
        " PopHarnessDesktop/{} ({})",
        env!("CARGO_PKG_VERSION"),
        profile.id
    );
    let shared_webview = shared.clone();
    let shell_webview = shell.clone();
    let _ = window.with_webview(move |platform| {
        use poph_desktop_tauri_core::guards::decide_permission;
        use webkit2gtk::{PermissionRequestExt, SettingsExt, WebViewExt};

        let webview = platform.inner();
        if let Some(settings) = webview.settings() {
            let base = settings
                .user_agent()
                .map(|value| value.to_string())
                .unwrap_or_default();
            if !base.ends_with(&suffix) {
                settings.set_user_agent(Some(&format!("{base}{suffix}")));
            }
            settings.set_enable_fullscreen(true);
            settings.set_javascript_can_access_clipboard(false);
        }

        let shared_permission = shared_webview.clone();
        webview.connect_permission_request(move |webview, request| {
            let url = webview
                .uri()
                .map(|value| value.to_string())
                .unwrap_or_default();
            let context = shared_permission.guard_context();
            let permission = permission_name(request);
            if decide_permission(permission, &url, &context) {
                request.allow();
            } else {
                request.deny();
            }
            true
        });

        let shell_load = shell_webview.clone();
        webview.connect_load_failed(move |webview, _event, failing_uri, error| {
            let is_main_frame = webview
                .uri()
                .map(|value| value.as_str() == failing_uri)
                .unwrap_or(true);
            let shell = shell_load.clone();
            let code = error.code();
            tauri::async_runtime::spawn(async move {
                shell.handle_remote_fail_load(code, is_main_frame).await;
            });
            true
        });
    });
}

#[cfg(target_os = "linux")]
fn permission_name(request: &webkit2gtk::PermissionRequest) -> &'static str {
    use webkit2gtk::glib::prelude::ObjectExt;
    let type_name = request.type_().name();
    match type_name {
        "WebKitNotificationPermissionRequest" => "notifications",
        "WebKitClipboardPermissionRequest" => "clipboard-read",
        "WebKitUserMediaPermissionRequest" => "media",
        "WebKitGeolocationPermissionRequest" => "geolocation",
        "WebKitPointerLockPermissionRequest" => "pointerLock",
        "WebKitDeviceInfoPermissionRequest" => "device-info",
        "WebKitMediaKeySystemPermissionRequest" => "midiSysex",
        "WebKitWebsiteDataAccessPermissionRequest" => "website-data",
        "WebKitInstallMissingMediaPluginsPermissionRequest" => "install-missing-media-plugins",
        other if other.contains("Fullscreen") => "fullscreen",
        _ => "other",
    }
}

#[cfg(not(target_os = "linux"))]
pub fn initialize_webview(
    _window: &WebviewWindow,
    _shared: &Arc<Shared>,
    _shell: &Arc<ShellController>,
    _profile: &ProductProfile,
) {
}
