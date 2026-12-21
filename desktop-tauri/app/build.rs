const COMMANDS: &[&str] = &[
    "desktop_get_server",
    "desktop_test_server",
    "desktop_save_server",
    "desktop_cancel",
    "desktop_retry",
    "desktop_locale",
    "desktop_local_state",
    "desktop_local_check",
    "desktop_local_run_step",
    "desktop_local_cancel",
    "desktop_local_settings_get",
    "desktop_local_settings_set",
    "desktop_local_start",
    "desktop_local_stop",
    "desktop_local_restart",
    "desktop_local_reveal_token",
    "desktop_local_open_folder",
    "desktop_choose",
    "desktop_local_test_llm",
    "desktop_back_to_choice",
    "console_host_is_supported",
    "console_host_notify",
    "console_host_local_session",
    "smoke_notify_click",
    "smoke_menu_event",
    "smoke_menu_state",
    "smoke_window_state",
    "proof_switch_server",
    "proof_quit",
];

fn main() {
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("failed to run tauri-build");
}
