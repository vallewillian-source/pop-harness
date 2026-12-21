fn main() {
    tauri_build::try_build(
        tauri_build::Attributes::new().app_manifest(
            tauri_build::AppManifest::new()
                .commands(&["console_host_is_supported", "console_host_ping"]),
        ),
    )
    .expect("failed to run tauri-build");
}
