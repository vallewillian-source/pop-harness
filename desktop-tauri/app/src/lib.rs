mod background;
mod console_host;
mod downloads;
mod ipc_desktop;
mod ipc_local;
mod menu;
mod notifications;
mod shell_glue;
mod single_instance;
mod smoke;
mod title;
mod tray;
mod window;
mod window_state;

use poph_desktop_tauri_core::guards::{GuardContext, is_app_origin_url, origin_for_current_url};
use poph_desktop_tauri_core::product::{ProductProfile, load_product_profile};
use poph_desktop_tauri_core::settings::{ServerKind, Settings, SettingsStore};
use poph_desktop_tauri_core::shell::{ShellController, ShellMode, ShellOptions};
use poph_desktop_tauri_core::variant::{
    Variant, parse_flag_value, parse_pop_product_arg, parse_pop_server_data_arg,
    parse_pop_user_data_arg,
};
use shell_glue::{
    APP_ORIGIN, AppState, AppSurface, BRIDGE_BUNDLE, HttpProbe, Shared, StorePort,
    create_private_dir, detect_locale, load_profile_logo, render_bridge_init_script,
};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{Manager, Url};

fn initial_bridge_origin(
    profile: &ProductProfile,
    settings: &Settings,
    dev_url: Option<&Url>,
) -> Option<String> {
    if let Some(url) = dev_url {
        return origin_for_current_url(url.as_str());
    }
    if profile.server.is_fixed() {
        return profile.server.fixed_url().map(str::to_string);
    }
    if settings.server_kind == Some(ServerKind::Local) {
        return None;
    }
    settings.server.clone()
}

pub fn run() {
    let argv: Vec<String> = std::env::args().collect();
    let app = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            ipc_desktop::desktop_get_server,
            ipc_desktop::desktop_test_server,
            ipc_desktop::desktop_save_server,
            ipc_desktop::desktop_cancel,
            ipc_desktop::desktop_retry,
            ipc_desktop::desktop_locale,
            ipc_desktop::desktop_choose,
            ipc_desktop::desktop_back_to_choice,
            ipc_local::desktop_local_state,
            ipc_local::desktop_local_check,
            ipc_local::desktop_local_run_step,
            ipc_local::desktop_local_cancel,
            ipc_local::desktop_local_settings_get,
            ipc_local::desktop_local_settings_set,
            ipc_local::desktop_local_start,
            ipc_local::desktop_local_stop,
            ipc_local::desktop_local_restart,
            ipc_local::desktop_local_reveal_token,
            ipc_local::desktop_local_open_folder,
            ipc_local::desktop_local_test_llm,
            console_host::console_host_is_supported,
            console_host::console_host_notify,
            console_host::console_host_local_session,
            notifications::smoke_notify_click,
            smoke::smoke_menu_event,
            smoke::smoke_menu_state,
            smoke::smoke_window_state,
            smoke::proof_switch_server,
            smoke::proof_quit,
        ])
        .on_menu_event(menu::handle_menu_event)
        .setup(move |app| {
            setup(app, argv.clone())?;
            Ok(())
        })
        .on_window_event(|window, event| {
            background::handle_window_event(window, event);
            if matches!(event, tauri::WindowEvent::Destroyed)
                && window.label() == "main"
                && let Some(state) = window.app_handle().try_state::<AppState>()
            {
                let shell = state.shell.clone();
                tauri::async_runtime::spawn(async move {
                    shell.handle_window_closed().await;
                });
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application");
    app.run(|app_handle, event| {
        background::handle_run_event(app_handle, &event);
    });
}

fn setup(app: &mut tauri::App, argv: Vec<String>) -> Result<(), Box<dyn std::error::Error>> {
    let dev_url = match parse_flag_value(&argv, "--url").value {
        Some(value) => Some(Url::parse(&value)?),
        None => None,
    };
    let is_packaged = parse_pop_product_arg(&argv).is_none();
    let resources = app.path().resource_dir().unwrap_or_default();
    let loaded = load_product_profile(&argv, is_packaged, &resources)
        .map_err(|error| format!("{}: {}", error.code.as_str(), error.message))?;
    let profile_dir = loaded.profile_dir.clone();
    let variant = Variant::desktop_tauri();
    let base_profile = loaded.profile;
    let profile = if base_profile.product_name.ends_with(&variant.name_suffix) {
        base_profile
    } else {
        variant.derived_profile(&base_profile)
    };

    let user_data_override = parse_pop_user_data_arg(&argv);
    let server_data_dir = parse_pop_server_data_arg(&argv);
    let user_data_dir = match &user_data_override {
        Some(directory) => {
            create_private_dir(directory)?;
            directory.clone()
        }
        None => app.path().app_config_dir()?,
    };
    let webview_data_dir = match &user_data_override {
        Some(directory) => {
            let directory = directory.join("webview");
            create_private_dir(&directory)?;
            Some(directory)
        }
        None => None,
    };

    let mut store = SettingsStore::new(user_data_dir.join("settings.json"));
    let initial_settings = store.load();
    let settings = Arc::new(Mutex::new(store));
    let locale = detect_locale();
    let logo_data_url = load_profile_logo(&profile_dir);
    let background_requested = background::parse_background_flag(&argv);
    let local = background::create_local_controller(
        app.handle(),
        &profile,
        &variant,
        locale,
        settings.clone(),
        is_packaged,
        server_data_dir.as_deref(),
    );
    let background_state = Arc::new(background::BackgroundState::new(
        app.handle().clone(),
        settings.clone(),
        local.clone(),
    ));
    let shared = Arc::new(Shared::new(
        app.handle().clone(),
        APP_ORIGIN.to_string(),
        "main".to_string(),
    ));
    let smoke_hooks = smoke::smoke_hooks_enabled(
        std::env::var(smoke::SMOKE_HOOKS_ENV).ok().as_deref(),
        is_packaged,
        &argv,
        cfg!(debug_assertions),
        tauri::utils::platform::bundle_type().is_some(),
    );
    shared.set_smoke_hooks(smoke_hooks);
    let proof_hooks =
        smoke::proof_hooks_enabled(std::env::var(smoke::PROOF_HOOKS_ENV).ok().as_deref(), &argv);
    shared.set_proof_hooks(proof_hooks);
    let local_port = Arc::new(ipc_local::LocalPort::new(
        local.clone(),
        background_state.clone(),
    ));
    let shell = Arc::new(ShellController::new(
        ShellOptions {
            profile: profile.clone(),
            logo_data_url,
            locale,
            app_origin: Some(APP_ORIGIN.to_string()),
            local: Some(local_port),
        },
        Arc::new(StorePort::new(settings.clone())),
        Arc::new(AppSurface::new(shared.clone())),
        Arc::new(HttpProbe),
    ));

    app.manage(AppState {
        shared: shared.clone(),
        shell: shell.clone(),
        settings: settings.clone(),
        profile_dir: profile_dir.clone(),
        locale,
        user_data_dir: user_data_dir.clone(),
        webview_data_dir: webview_data_dir.clone(),
        server_data_dir,
        local,
        background: background_state,
    });

    single_instance::bind_app_handle(app.handle().clone());
    if !single_instance::acquire(&user_data_dir) {
        app.handle().exit(0);
        return Ok(());
    }

    title::set_product_name(&profile.product_name);
    background::apply_initial_login_item(&profile, initial_settings.local.start_at_login);

    let initial_bridge_origin =
        initial_bridge_origin(&profile, &initial_settings, dev_url.as_ref());
    let initial_script = render_bridge_init_script(initial_bridge_origin.as_deref(), BRIDGE_BUNDLE);
    #[cfg(not(target_os = "linux"))]
    {
        let rebuild_shared = shared.clone();
        let rebuild_shell = shell.clone();
        let rebuild_profile = profile.clone();
        let rebuild_settings = settings.clone();
        let rebuild_app = app.handle().clone();
        let rebuild_webview_dir = webview_data_dir.clone();
        let rebuild_dev_url = dev_url.clone();
        let rebuild_product_name = profile.product_name.clone();
        shared.set_bridge_rebuilder(Arc::new(move |origin| {
            window::rebuild_main_window(
                &rebuild_app,
                &rebuild_shared,
                &rebuild_shell,
                &rebuild_profile,
                &rebuild_settings,
                rebuild_webview_dir.clone(),
                rebuild_dev_url.clone(),
                &rebuild_product_name,
                origin,
            );
        }));
    }
    let window = window::create_main_window(
        app.handle(),
        &shared,
        &initial_settings,
        webview_data_dir,
        dev_url.clone(),
        profile.product_name.clone(),
        Some(&initial_script),
    )?;
    shared.mark_bridge_installed(initial_bridge_origin.as_deref());
    background::apply_start_hidden(&window, background_requested);
    window_state::attach(&window, settings.clone());
    window::initialize_webview(&window, &shared, &shell, &profile);
    menu::install(app.handle(), &profile);
    tray::install(app.handle());
    notifications::init(
        app.handle(),
        shared.clone(),
        &profile_dir,
        &profile.product_name,
        &argv,
        is_packaged,
    );

    match dev_url {
        Some(url) => {
            if let Some(origin) = origin_for_current_url(url.as_str()) {
                let context = GuardContext {
                    server_origin: Some(origin),
                    login_origin: None,
                    app_origin: APP_ORIGIN.to_string(),
                };
                shared.set_local_contents(is_app_origin_url(url.as_str(), APP_ORIGIN));
                shared.set_guard_context(&context);
            }
        }
        None => {
            let start_shell = shell.clone();
            let start_app = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                start_shell.start().await;
                background::sync_tray(&start_app);
            });
        }
    }

    let retry_shell = shell.clone();
    tauri::async_runtime::spawn(async move {
        let ticks_needed =
            (poph_desktop_tauri_core::shell::offline_retry_interval_ms() / 1000).max(1);
        let mut ticks = 0;
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if retry_shell.mode().await == ShellMode::Offline
                && retry_shell.offline_timer_active().await
            {
                ticks += 1;
                if ticks >= ticks_needed {
                    ticks = 0;
                    retry_shell.auto_retry().await;
                }
            } else {
                ticks = 0;
            }
        }
    });

    Ok(())
}
