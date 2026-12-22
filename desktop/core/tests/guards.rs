use poph_desktop_tauri_core::guards::{
    ALLOWED_PERMISSIONS, APP_ORIGIN_GLOBAL, BridgeScriptConfig, GuardContext,
    LOCAL_CONTENTS_POLICY, NavigationPolicy, REMOTE_CONTENTS_POLICY, REPORT_PAGE_READY_GLOBAL,
    SERVER_ORIGIN_GLOBAL, blob_origin, bridge_script_update_needed, decide_navigation,
    decide_permission, decide_window_open, is_allowed_external_url, is_app_origin_url,
    is_local_app_origin, is_offline_failure_trigger, local_app_origin, origin_for_current_url,
    render_bridge_init_script, tauri_local_origin, windows_local_origin,
};

fn http_context() -> GuardContext {
    GuardContext::new(
        Some("http://127.0.0.1:43123".to_string()),
        Some("https://auth.example.com".to_string()),
        "app://local",
    )
}

fn https_context() -> GuardContext {
    GuardContext::new(
        Some("https://harness.example.com".to_string()),
        None,
        "app://local",
    )
}

fn unconfigured_context() -> GuardContext {
    GuardContext::new(None, None, "app://local")
}

type NavigationCase = (
    &'static str,
    &'static str,
    bool,
    GuardContext,
    NavigationPolicy,
    &'static str,
);

fn navigation_cases() -> Vec<NavigationCase> {
    let http = http_context();
    let https = https_context();
    vec![
        (
            "server http origin",
            "http://127.0.0.1:43123/agents?tab=1#top",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "allow",
        ),
        (
            "server https origin",
            "https://harness.example.com/admin",
            true,
            https.clone(),
            NavigationPolicy::default(),
            "allow",
        ),
        (
            "login_url origin",
            "https://auth.example.com/login?return=abc",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "allow",
        ),
        (
            "app origin connect page",
            "app://local/connect.html",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "allow",
        ),
        (
            "app origin offline page with fragment",
            "app://local/offline.html#retry",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "allow",
        ),
        (
            "foreign https main frame goes external",
            "https://docs.example.org/help",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "external",
        ),
        (
            "foreign http main frame goes external",
            "http://docs.example.org/help",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "external",
        ),
        (
            "foreign subframe denied",
            "https://docs.example.org/frame",
            false,
            http.clone(),
            NavigationPolicy::default(),
            "deny",
        ),
        (
            "mailto main frame goes external",
            "mailto:help@example.com",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "external",
        ),
        (
            "tel main frame goes external",
            "tel:+5511999999999",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "external",
        ),
        (
            "mailto subframe denied",
            "mailto:help@example.com",
            false,
            http.clone(),
            NavigationPolicy::default(),
            "deny",
        ),
        (
            "javascript scheme denied",
            "javascript:alert(1)",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "deny",
        ),
        (
            "data scheme denied",
            "data:text/html,<script>alert(1)</script>",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "deny",
        ),
        (
            "file scheme denied",
            "file:///etc/passwd",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "deny",
        ),
        (
            "about blank denied",
            "about:blank",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "deny",
        ),
        (
            "same origin blob navigation denied",
            "blob:http://127.0.0.1:43123/uuid",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "deny",
        ),
        (
            "cross origin blob navigation denied",
            "blob:https://evil.example/uuid",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "deny",
        ),
        (
            "blob null navigation denied",
            "blob:null/uuid",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "deny",
        ),
        (
            "chrome scheme denied",
            "chrome://settings",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "deny",
        ),
        (
            "devtools scheme denied",
            "devtools://devtools/bundled/inspector.html",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "deny",
        ),
        (
            "ftp scheme denied",
            "ftp://files.example.com/file",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "deny",
        ),
        (
            "credentials in server origin denied",
            "http://user:pass@127.0.0.1:43123/",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "deny",
        ),
        (
            "credentials in login origin denied",
            "https://user:pass@auth.example.com/login",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "deny",
        ),
        (
            "app origin in remote policy denied",
            "app://local/connect.html",
            true,
            http.clone(),
            NavigationPolicy {
                allow_app_origin: false,
                ..NavigationPolicy::default()
            },
            "deny",
        ),
        (
            "foreign app host denied",
            "app://other/connect.html",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "deny",
        ),
        (
            "server origin in local policy denied",
            "http://127.0.0.1:43123/",
            true,
            http.clone(),
            NavigationPolicy {
                allow_server_origins: false,
                ..NavigationPolicy::default()
            },
            "deny",
        ),
        (
            "app origin in local policy allowed",
            "app://local/connect.html",
            true,
            http.clone(),
            NavigationPolicy {
                allow_server_origins: false,
                ..NavigationPolicy::default()
            },
            "allow",
        ),
        (
            "foreign https external disabled denied",
            "https://docs.example.org",
            true,
            http.clone(),
            NavigationPolicy {
                allow_external_open: false,
                ..NavigationPolicy::default()
            },
            "deny",
        ),
        (
            "different port on http server external",
            "http://127.0.0.1:18492/",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "external",
        ),
        (
            "different scheme same host external",
            "https://127.0.0.1:43123/",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "external",
        ),
        (
            "subframe server origin allowed",
            "http://127.0.0.1:43123/embed",
            false,
            http.clone(),
            NavigationPolicy::default(),
            "allow",
        ),
        (
            "empty url denied",
            "",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "deny",
        ),
        (
            "invalid url denied",
            "not a url",
            true,
            http.clone(),
            NavigationPolicy::default(),
            "deny",
        ),
        (
            "unconfigured context server denied external",
            "https://harness.example.com/",
            true,
            unconfigured_context(),
            NavigationPolicy::default(),
            "external",
        ),
        (
            "tauri app origin allowed",
            "tauri://localhost/connect.html",
            true,
            GuardContext::new(
                Some("http://127.0.0.1:18491".to_string()),
                None,
                "tauri://localhost",
            ),
            NavigationPolicy::default(),
            "allow",
        ),
        (
            "foreign tauri host denied",
            "tauri://other/connect.html",
            true,
            GuardContext::new(
                Some("http://127.0.0.1:18491".to_string()),
                None,
                "tauri://localhost",
            ),
            NavigationPolicy::default(),
            "deny",
        ),
    ]
}

type WindowOpenCase = (
    &'static str,
    &'static str,
    GuardContext,
    Option<&'static str>,
    &'static str,
);

fn window_open_cases() -> Vec<WindowOpenCase> {
    let http = http_context();
    let server_opener = Some("http://127.0.0.1:43123/agents");
    vec![
        (
            "server origin link externalized",
            "http://127.0.0.1:43123/agents",
            http.clone(),
            server_opener,
            "external",
        ),
        (
            "login origin link externalized",
            "https://auth.example.com/authorize",
            http.clone(),
            server_opener,
            "external",
        ),
        (
            "foreign https external",
            "https://docs.example.org",
            http.clone(),
            server_opener,
            "external",
        ),
        (
            "foreign http external",
            "http://docs.example.org",
            http.clone(),
            server_opener,
            "external",
        ),
        (
            "mailto external",
            "mailto:help@example.com",
            http.clone(),
            server_opener,
            "external",
        ),
        (
            "tel external",
            "tel:+5511999999999",
            http.clone(),
            server_opener,
            "external",
        ),
        (
            "server origin blob with server opener allowed",
            "blob:http://127.0.0.1:43123/1234",
            http.clone(),
            server_opener,
            "allow",
        ),
        (
            "server origin blob with server subpath opener allowed",
            "blob:http://127.0.0.1:43123/1234",
            http.clone(),
            Some("http://127.0.0.1:43123/inbox?x=1"),
            "allow",
        ),
        (
            "server origin blob with login opener denied",
            "blob:http://127.0.0.1:43123/1234",
            http.clone(),
            Some("https://auth.example.com/login"),
            "deny",
        ),
        (
            "server origin blob with app opener denied",
            "blob:http://127.0.0.1:43123/1234",
            http.clone(),
            Some("app://local/connect.html"),
            "deny",
        ),
        (
            "server origin blob with foreign opener denied",
            "blob:http://127.0.0.1:43123/1234",
            http.clone(),
            Some("https://evil.example/"),
            "deny",
        ),
        (
            "server origin blob without opener denied",
            "blob:http://127.0.0.1:43123/1234",
            http.clone(),
            None,
            "deny",
        ),
        (
            "login origin blob with server opener denied",
            "blob:https://auth.example.com/1234",
            http.clone(),
            server_opener,
            "deny",
        ),
        (
            "login origin blob with login opener denied",
            "blob:https://auth.example.com/1234",
            http.clone(),
            Some("https://auth.example.com/login"),
            "deny",
        ),
        (
            "app origin blob with app opener denied",
            "blob:app://local/1234",
            http.clone(),
            Some("app://local/connect.html"),
            "deny",
        ),
        (
            "cross origin blob denied",
            "blob:https://evil.example/1234",
            http.clone(),
            server_opener,
            "deny",
        ),
        (
            "blob null denied",
            "blob:null/1234",
            http.clone(),
            server_opener,
            "deny",
        ),
        (
            "blob file denied",
            "blob:file:///etc/passwd",
            http.clone(),
            server_opener,
            "deny",
        ),
        (
            "javascript denied",
            "javascript:alert(1)",
            http.clone(),
            server_opener,
            "deny",
        ),
        (
            "data denied",
            "data:text/html,hello",
            http.clone(),
            server_opener,
            "deny",
        ),
        (
            "file denied",
            "file:///tmp/a.html",
            http.clone(),
            server_opener,
            "deny",
        ),
        (
            "about denied",
            "about:blank",
            http.clone(),
            server_opener,
            "deny",
        ),
        (
            "credentials denied",
            "http://user:pass@127.0.0.1:43123/",
            http.clone(),
            server_opener,
            "deny",
        ),
        (
            "invalid denied",
            "not a url",
            http.clone(),
            server_opener,
            "deny",
        ),
    ]
}

#[test]
fn decision_tables_have_at_least_thirty_cases() {
    assert!(navigation_cases().len() + window_open_cases().len() + permission_cases().len() >= 30);
}

#[test]
fn decide_navigation_matches_the_electron_decision_table() {
    for (name, url, main_frame, context, policy, expected) in navigation_cases() {
        let decision = decide_navigation(url, main_frame, &context, policy);
        assert_eq!(decision.action(), expected, "{name}");
        if decision.action() == "external" {
            assert_eq!(decision.url(), Some(url), "{name}");
        }
    }
}

#[test]
fn decide_window_open_matches_the_electron_decision_table() {
    for (name, url, context, opener, expected) in window_open_cases() {
        let decision = decide_window_open(url, &context, opener);
        assert_eq!(decision.action(), expected, "{name}");
        if decision.action() == "external" {
            assert_eq!(decision.url(), Some(url), "{name}");
        }
    }
}

fn permission_cases() -> Vec<(&'static str, &'static str, &'static str, GuardContext, bool)> {
    let http = http_context();
    vec![
        (
            "notifications from server",
            "notifications",
            "http://127.0.0.1:43123/agents",
            http.clone(),
            true,
        ),
        (
            "clipboard sanitized write from server",
            "clipboard-sanitized-write",
            "http://127.0.0.1:43123/",
            http.clone(),
            true,
        ),
        (
            "clipboard read from server",
            "clipboard-read",
            "http://127.0.0.1:43123/",
            http.clone(),
            true,
        ),
        (
            "fullscreen from server",
            "fullscreen",
            "http://127.0.0.1:43123/",
            http.clone(),
            true,
        ),
        (
            "pointer lock denied",
            "pointerLock",
            "http://127.0.0.1:43123/",
            http.clone(),
            false,
        ),
        (
            "camera media denied",
            "media",
            "http://127.0.0.1:43123/",
            http.clone(),
            false,
        ),
        (
            "microphone denied",
            "microphone",
            "http://127.0.0.1:43123/",
            http.clone(),
            false,
        ),
        (
            "geolocation denied",
            "geolocation",
            "http://127.0.0.1:43123/",
            http.clone(),
            false,
        ),
        (
            "midi denied",
            "midi",
            "http://127.0.0.1:43123/",
            http.clone(),
            false,
        ),
        (
            "midi sysex denied",
            "midiSysex",
            "http://127.0.0.1:43123/",
            http.clone(),
            false,
        ),
        (
            "hid denied",
            "hid",
            "http://127.0.0.1:43123/",
            http.clone(),
            false,
        ),
        (
            "serial denied",
            "serial",
            "http://127.0.0.1:43123/",
            http.clone(),
            false,
        ),
        (
            "usb denied",
            "usb",
            "http://127.0.0.1:43123/",
            http.clone(),
            false,
        ),
        (
            "display capture denied",
            "display-capture",
            "http://127.0.0.1:43123/",
            http.clone(),
            false,
        ),
        (
            "notifications from login origin denied",
            "notifications",
            "https://auth.example.com/login",
            http.clone(),
            false,
        ),
        (
            "notifications from app origin denied",
            "notifications",
            "app://local/connect.html",
            http.clone(),
            false,
        ),
        (
            "notifications from foreign origin denied",
            "notifications",
            "https://evil.example/",
            http.clone(),
            false,
        ),
        (
            "notifications from different port denied",
            "notifications",
            "http://127.0.0.1:18492/",
            http.clone(),
            false,
        ),
        (
            "notifications with empty url denied",
            "notifications",
            "",
            http.clone(),
            false,
        ),
        (
            "notifications without server origin denied",
            "notifications",
            "http://127.0.0.1:43123/",
            unconfigured_context(),
            false,
        ),
    ]
}

#[test]
fn decide_permission_matches_the_electron_decision_table() {
    for (name, permission, url, context, expected) in permission_cases() {
        assert_eq!(
            decide_permission(permission, url, &context),
            expected,
            "{name}"
        );
    }
    assert!(!decide_permission(
        "notifications",
        "http://user:pass@127.0.0.1:43123/",
        &http_context()
    ));
    assert!(decide_permission(
        "notifications",
        "http://127.0.0.1:43123",
        &http_context()
    ));
    assert_eq!(ALLOWED_PERMISSIONS.len(), 4);
}

#[test]
fn is_allowed_external_url_matches_the_electron_table() {
    for url in [
        "https://example.com/help",
        "http://127.0.0.1:43123/path",
        "mailto:help@example.com",
        "tel:+5511999999999",
    ] {
        assert!(is_allowed_external_url(url), "{url}");
    }
    for url in [
        "javascript:alert(1)",
        "data:text/html,hello",
        "file:///etc/passwd",
        "ftp://example.com/file",
        "about:blank",
        "blob:http://127.0.0.1:43123/uuid",
        "http://user:pass@example.com/",
        "",
        "not a url",
    ] {
        assert!(!is_allowed_external_url(url), "{url}");
    }
}

#[test]
fn is_offline_failure_trigger_matches_the_electron_table() {
    assert!(!is_offline_failure_trigger(-3, true));
    assert!(is_offline_failure_trigger(-105, true));
    assert!(is_offline_failure_trigger(-102, true));
    assert!(!is_offline_failure_trigger(-105, false));
}

#[test]
fn blob_origin_parses_http_and_app_targets() {
    assert_eq!(
        blob_origin("blob:http://127.0.0.1:43123/uuid"),
        Some("http://127.0.0.1:43123".to_string())
    );
    assert_eq!(
        blob_origin("blob:app://local/uuid"),
        Some("app://local".to_string())
    );
    assert_eq!(blob_origin("blob:https://user:pass@example.com/uuid"), None);
    assert_eq!(blob_origin("blob:null/uuid"), None);
    assert_eq!(blob_origin("https://example.com"), None);
}

#[test]
fn origin_for_current_url_handles_http_and_app_origins() {
    assert_eq!(
        origin_for_current_url("http://127.0.0.1:43123/agents?tab=1"),
        Some("http://127.0.0.1:43123".to_string())
    );
    assert_eq!(
        origin_for_current_url("app://local/connect.html"),
        Some("app://local".to_string())
    );
    assert_eq!(
        origin_for_current_url("tauri://localhost/connect.html"),
        Some("tauri://localhost".to_string())
    );
    assert_eq!(
        origin_for_current_url("http://tauri.localhost/connect.html"),
        Some("http://tauri.localhost".to_string())
    );
    assert_eq!(origin_for_current_url(""), None);
    assert_eq!(origin_for_current_url("not a url"), None);
    assert_eq!(origin_for_current_url("app://user:pass@local/x"), None);
}

fn local_origin_context(app_origin: &str) -> GuardContext {
    GuardContext::new(Some("http://127.0.0.1:43123".to_string()), None, app_origin)
}

#[test]
fn local_app_origin_comes_from_one_shared_source_per_platform() {
    assert_eq!(tauri_local_origin(), "tauri://localhost");
    assert_eq!(windows_local_origin(), "http://tauri.localhost");
    if cfg!(target_os = "windows") {
        assert_eq!(local_app_origin(), windows_local_origin());
    } else {
        assert_eq!(local_app_origin(), tauri_local_origin());
    }
    assert!(is_local_app_origin("tauri://localhost"));
    assert!(is_local_app_origin("http://tauri.localhost"));
    for lookalike in [
        "tauri://localhost.evil.test",
        "http://tauri.localhost.evil.test",
        "https://tauri.localhost",
        "http://localhost",
        "https://tauri.localhost:443",
        "tauri://localhost:8080",
        "http://evil.tauri.localhost",
    ] {
        assert!(!is_local_app_origin(lookalike), "{lookalike}");
    }
}

#[test]
fn navigation_accepts_both_local_origins_in_local_policy_only() {
    for origin in [tauri_local_origin(), windows_local_origin()] {
        let context = local_origin_context(origin);
        let page = format!("{origin}/connect.html");
        assert_eq!(
            decide_navigation(&page, true, &context, LOCAL_CONTENTS_POLICY).action(),
            "allow",
            "{origin}"
        );
        assert_eq!(
            decide_navigation(&page, true, &context, REMOTE_CONTENTS_POLICY).action(),
            "deny",
            "{origin}"
        );
        assert!(is_app_origin_url(&page, origin), "{origin}");
    }
}

#[test]
fn navigation_rejects_lookalike_local_origins() {
    let tauri_context = local_origin_context(tauri_local_origin());
    for url in [
        "tauri://localhost.evil.test/connect.html",
        "tauri://localhost:8080/connect.html",
        "tauri://user:pass@localhost/connect.html",
        "http://tauri.localhost/connect.html",
        "https://tauri.localhost/connect.html",
    ] {
        let decision = decide_navigation(url, true, &tauri_context, LOCAL_CONTENTS_POLICY);
        assert_ne!(decision.action(), "allow", "{url}");
        assert!(!is_app_origin_url(url, tauri_local_origin()), "{url}");
    }
    let windows_context = local_origin_context(windows_local_origin());
    for url in [
        "http://tauri.localhost.evil.test/connect.html",
        "https://tauri.localhost/connect.html",
        "http://tauri.localhost:43124/connect.html",
        "http://user:pass@tauri.localhost/connect.html",
        "http://evil.tauri.localhost/connect.html",
        "http://tauri.localhost@evil.test/connect.html",
        "tauri://localhost/connect.html",
    ] {
        let decision = decide_navigation(url, true, &windows_context, LOCAL_CONTENTS_POLICY);
        assert_ne!(decision.action(), "allow", "{url}");
        assert!(!is_app_origin_url(url, windows_local_origin()), "{url}");
    }
}

#[test]
fn bridge_script_renders_app_origin_server_origin_and_ready_flag() {
    let config = BridgeScriptConfig {
        app_origin: windows_local_origin().to_string(),
        server_origin: Some("http://127.0.0.1:7480".to_string()),
        report_page_ready: true,
    };
    let script = render_bridge_init_script(&config, "BUNDLE_SOURCE");
    assert_eq!(
        script,
        "window.__POPH_APP_ORIGIN__=\"http://tauri.localhost\";\nwindow.__POPH_SERVER_ORIGIN__=\"http://127.0.0.1:7480\";\nwindow.__POPH_REPORT_PAGE_READY__=true;\nBUNDLE_SOURCE"
    );
    assert_eq!(APP_ORIGIN_GLOBAL, "__POPH_APP_ORIGIN__");
    assert_eq!(SERVER_ORIGIN_GLOBAL, "__POPH_SERVER_ORIGIN__");
    assert_eq!(REPORT_PAGE_READY_GLOBAL, "__POPH_REPORT_PAGE_READY__");
    let linux_script = render_bridge_init_script(
        &BridgeScriptConfig {
            app_origin: tauri_local_origin().to_string(),
            server_origin: None,
            report_page_ready: false,
        },
        "BUNDLE_SOURCE",
    );
    assert_eq!(
        linux_script,
        "window.__POPH_APP_ORIGIN__=\"tauri://localhost\";\nwindow.__POPH_SERVER_ORIGIN__=null;\nwindow.__POPH_REPORT_PAGE_READY__=false;\nBUNDLE_SOURCE"
    );
}

#[test]
fn bridge_script_is_reinstalled_only_when_the_server_origin_changes() {
    assert!(bridge_script_update_needed(None, None));
    assert!(bridge_script_update_needed(
        None,
        Some("http://127.0.0.1:7480")
    ));
    assert!(!bridge_script_update_needed(Some(None), None));
    assert!(bridge_script_update_needed(
        Some(None),
        Some("http://127.0.0.1:7480")
    ));
    assert!(!bridge_script_update_needed(
        Some(Some("http://127.0.0.1:7480")),
        Some("http://127.0.0.1:7480")
    ));
    assert!(bridge_script_update_needed(
        Some(Some("http://127.0.0.1:7480")),
        Some("http://127.0.0.1:7481")
    ));
    assert!(bridge_script_update_needed(
        Some(Some("http://127.0.0.1:7480")),
        None
    ));
}
