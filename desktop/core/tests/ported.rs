use poph_desktop_tauri_core::geometry::{
    Rect, choose_initial_bounds, default_window_bounds, is_bounds_visible, normalize_window_bounds,
    restore_window_bounds,
};
use poph_desktop_tauri_core::locale::{Locale, resolve_locale};
use poph_desktop_tauri_core::probe::{
    HttpClient, HttpError, HttpErrorKind, HttpResponse, ProbeErrorCode, ProbeResult,
    classify_probe_error, classify_probe_error_parts, login_url_origin, probe_server,
    probe_server_with_timeout,
};
use poph_desktop_tauri_core::product::{
    PRODUCT_PROFILE_SCHEMA, ProductLoadErrorCode, ProductPathErrorCode, is_http_origin,
    load_product_profile, resolve_product_path, validate_product_profile,
};
use poph_desktop_tauri_core::settings::{
    SETTINGS_SCHEMA, ServerKind, SettingsStore, WindowState, default_local_settings,
    empty_settings, parse_settings,
};
use poph_desktop_tauri_core::url::{
    NormalizeServerInputResult, ServerInputWarning, normalize_server_input,
};
use poph_desktop_tauri_core::variant::{
    VARIANT_JSON, Variant, parse_pop_server_data_arg, parse_pop_user_data_arg,
};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let serial = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "poph-tauri-core-{}-{}-{}",
        label,
        std::process::id(),
        serial
    ));
    fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn error_codes(input: &Value) -> Vec<&'static str> {
    match validate_product_profile(input) {
        Ok(_) => Vec::new(),
        Err(errors) => errors.iter().map(|e| e.code.as_str()).collect(),
    }
}

fn error_fields(input: &Value) -> Vec<String> {
    match validate_product_profile(input) {
        Ok(_) => Vec::new(),
        Err(errors) => errors.iter().map(|e| e.field.clone()).collect(),
    }
}

fn prompt_profile() -> Value {
    json!({
        "schema": 1,
        "id": "pop-harness",
        "appId": "io.github.vallewillian-source.popharness",
        "productName": "POP Harness",
        "executableName": "pop-harness",
        "description": "POP Harness Console desktop app",
        "linuxCategory": "Network",
        "server": {"mode": "prompt"}
    })
}

fn patched(mut value: Value, key: &str, replacement: Value) -> Value {
    value
        .as_object_mut()
        .expect("object")
        .insert(key.to_string(), replacement);
    value
}

#[test]
fn product_schema_constant_and_prompt_profile() {
    assert_eq!(PRODUCT_PROFILE_SCHEMA, 1);
    let profile = validate_product_profile(&prompt_profile()).expect("valid prompt");
    assert_eq!(profile.id, "pop-harness");
    assert_eq!(profile.app_id, "io.github.vallewillian-source.popharness");
    assert!(profile.server.is_prompt());
    let with_local = patched(
        prompt_profile(),
        "server",
        json!({"mode": "prompt", "local": true}),
    );
    assert!(validate_product_profile(&with_local).is_ok());
    let with_local_false = patched(
        prompt_profile(),
        "server",
        json!({"mode": "prompt", "local": false}),
    );
    assert!(validate_product_profile(&with_local_false).is_ok());
    let loaded = validate_product_profile(&with_local).expect("local flag");
    assert!(loaded.server.local_enabled());
}

#[test]
fn product_fixed_profile_and_server_local_rejection() {
    let fixed = patched(
        prompt_profile(),
        "server",
        json!({"mode": "fixed", "url": "http://127.0.0.1:18491"}),
    );
    let profile = validate_product_profile(&fixed).expect("valid fixed");
    assert_eq!(profile.server.fixed_url(), Some("http://127.0.0.1:18491"));
    let with_local = patched(
        prompt_profile(),
        "server",
        json!({"mode": "fixed", "url": "http://127.0.0.1:18491", "local": true}),
    );
    assert_eq!(error_codes(&with_local), vec!["unknown_server_key"]);
    assert_eq!(error_fields(&with_local), vec!["server.local"]);
    for local in [json!("true"), json!(1), Value::Null, json!({})] {
        let input = patched(
            prompt_profile(),
            "server",
            json!({"mode": "prompt", "local": local}),
        );
        assert_eq!(error_codes(&input), vec!["invalid_server_local"]);
    }
}

#[test]
fn product_rejects_non_object_unknown_and_missing_keys() {
    for input in [
        Value::Null,
        json!([]),
        json!("profile"),
        json!(42),
        json!(true),
    ] {
        assert_eq!(error_codes(&input), vec!["not_object"], "{input}");
    }
    let unknown = patched(prompt_profile(), "extra", json!("value"));
    assert_eq!(error_codes(&unknown), vec!["unknown_key"]);
    assert_eq!(error_fields(&unknown), vec!["extra"]);
    for key in [
        "schema",
        "id",
        "appId",
        "productName",
        "executableName",
        "description",
        "linuxCategory",
        "server",
    ] {
        let mut input = prompt_profile();
        input.as_object_mut().expect("object").remove(key);
        assert!(
            error_codes(&input).contains(&"missing_key"),
            "missing {key}"
        );
        assert!(error_fields(&input).iter().any(|f| f == key), "field {key}");
    }
}

#[test]
fn product_field_validation_cases() {
    for schema in [json!(0), json!(2), json!("1"), Value::Null] {
        assert_eq!(
            error_codes(&patched(prompt_profile(), "schema", schema)),
            vec!["invalid_schema"]
        );
    }
    for id in ["pop-harness", "pop", "console-2", "a1-b2-c3"] {
        assert_eq!(
            error_codes(&patched(prompt_profile(), "id", json!(id))),
            Vec::<&str>::new(),
            "{id}"
        );
    }
    for id in [
        "",
        "POP-Harness",
        "pop_harness",
        "-pop",
        "pop-",
        "pop--harness",
        "pop harness",
        "pop.harness",
    ] {
        assert_eq!(
            error_codes(&patched(prompt_profile(), "id", json!(id))),
            vec!["invalid_id"],
            "{id}"
        );
    }
    assert_eq!(
        error_codes(&patched(prompt_profile(), "id", json!(12))),
        vec!["invalid_id"]
    );
    for app_id in [
        "io.github.vallewillian-source.popharness",
        "com.example.console",
        "org.example-team.app",
        "Com.Example.App",
    ] {
        assert_eq!(
            error_codes(&patched(prompt_profile(), "appId", json!(app_id))),
            Vec::<&str>::new(),
            "{app_id}"
        );
    }
    for app_id in [
        "",
        "single",
        ".leading",
        "trailing.",
        "double..dot",
        "com.-bad.app",
        "com.bad-.app",
        "com.bad label.app",
        "com.1bad.app",
    ] {
        assert_eq!(
            error_codes(&patched(prompt_profile(), "appId", json!(app_id))),
            vec!["invalid_app_id"],
            "{app_id}"
        );
    }
    assert_eq!(
        error_codes(&patched(prompt_profile(), "appId", json!(42))),
        vec!["invalid_app_id"]
    );
    for name in [json!(""), json!("   "), json!(12), Value::Null] {
        assert_eq!(
            error_codes(&patched(prompt_profile(), "productName", name)),
            vec!["invalid_product_name"]
        );
    }
    for exe in ["pop-harness", "app", "desktop-2", "web-1"] {
        assert_eq!(
            error_codes(&patched(prompt_profile(), "executableName", json!(exe))),
            Vec::<&str>::new()
        );
    }
    for exe in [
        "",
        "Pop-Harness",
        "pop_harness",
        "pop harness",
        "pop.harness",
        "pop/harness",
    ] {
        assert_eq!(
            error_codes(&patched(prompt_profile(), "executableName", json!(exe))),
            vec!["invalid_executable_name"],
            "{exe}"
        );
    }
    assert_eq!(
        error_codes(&patched(prompt_profile(), "executableName", json!(7))),
        vec!["invalid_executable_name"]
    );
    for description in [json!(""), json!("A description")] {
        assert_eq!(
            error_codes(&patched(prompt_profile(), "description", description)),
            Vec::<&str>::new()
        );
    }
    for description in [json!(12), Value::Null, json!([])] {
        assert_eq!(
            error_codes(&patched(prompt_profile(), "description", description)),
            vec!["invalid_description"]
        );
    }
    for category in ["Network", "Office", "Utility", ""] {
        assert_eq!(
            error_codes(&patched(prompt_profile(), "linuxCategory", json!(category))),
            Vec::<&str>::new()
        );
    }
    for category in [json!(12), Value::Null, json!([]), json!({})] {
        assert_eq!(
            error_codes(&patched(prompt_profile(), "linuxCategory", category)),
            vec!["invalid_linux_category"]
        );
    }
}

#[test]
fn product_server_validation_cases() {
    for server in [Value::Null, json!("prompt"), json!([]), json!(5)] {
        assert_eq!(
            error_codes(&patched(prompt_profile(), "server", server)),
            vec!["invalid_server"]
        );
    }
    for mode in [json!(""), json!("auto"), json!("PROMPT"), json!(1)] {
        let input = patched(prompt_profile(), "server", json!({"mode": mode}));
        assert_eq!(error_codes(&input), vec!["invalid_server_mode"]);
    }
    let prompt_url = patched(
        prompt_profile(),
        "server",
        json!({"mode": "prompt", "url": "http://127.0.0.1:18491"}),
    );
    assert_eq!(error_codes(&prompt_url), vec!["unknown_server_key"]);
    let fixed_extra = patched(
        prompt_profile(),
        "server",
        json!({"mode": "fixed", "url": "http://127.0.0.1:18491", "extra": true}),
    );
    assert_eq!(error_codes(&fixed_extra), vec!["unknown_server_key"]);
    let fixed_missing = patched(prompt_profile(), "server", json!({"mode": "fixed"}));
    assert_eq!(error_codes(&fixed_missing), vec!["missing_server_url"]);
    for url in [
        "",
        "not-a-url",
        "example.com",
        "ftp://example.com",
        "ws://example.com",
        "https://example.com/",
        "http://127.0.0.1:18491/",
        "http://example.com/path",
        "http://example.com//",
        "http://example.com/?query=1",
        "http://example.com?query=1",
        "http://example.com/#fragment",
        "http://example.com#fragment",
        "http://user:pass@example.com",
        " http://example.com",
        "http://example.com ",
        "http://example.com/./",
    ] {
        let input = patched(
            prompt_profile(),
            "server",
            json!({"mode": "fixed", "url": url}),
        );
        assert_eq!(error_codes(&input), vec!["invalid_server_url"], "{url}");
    }
    let mut multi = prompt_profile();
    multi
        .as_object_mut()
        .expect("object")
        .insert("unknownField".to_string(), json!(true));
    multi
        .as_object_mut()
        .expect("object")
        .insert("schema".to_string(), json!(2));
    multi
        .as_object_mut()
        .expect("object")
        .insert("id".to_string(), json!("Bad"));
    let codes = error_codes(&multi);
    assert!(codes.contains(&"unknown_key"));
    assert!(codes.contains(&"invalid_schema"));
    assert!(codes.contains(&"invalid_id"));
}

#[test]
fn http_origin_cases() {
    for value in [
        "http://127.0.0.1:18491",
        "http://localhost:8080",
        "https://example.com",
        "http://[::1]:18491",
    ] {
        assert!(is_http_origin(value), "{value}");
    }
    for value in [
        "",
        "https://example.com/",
        "example.com",
        "ftp://example.com",
        "http://example.com/path",
        "http://example.com/?query=1",
        "http://example.com/#fragment",
        "http://user:pass@example.com",
        "http://example.com:80",
        " https://example.com",
    ] {
        assert!(!is_http_origin(value), "{value}");
    }
}

#[test]
fn product_loader_paths_and_files() {
    let packaged = resolve_product_path(
        &["--pop-product".to_string(), "/ignored".to_string()],
        true,
        Path::new("/opt/app/resources"),
    )
    .expect("packaged");
    assert_eq!(packaged.path, Path::new("/opt/app/resources/product.json"));
    assert_eq!(packaged.profile_dir, Path::new("/opt/app/resources"));
    let missing = resolve_product_path(
        &["electron".to_string(), ".".to_string()],
        false,
        Path::new("/resources"),
    )
    .expect_err("missing arg");
    assert_eq!(missing.code, ProductPathErrorCode::MissingProductArg);
    let equals = resolve_product_path(
        &["--pop-product=/tmp/profile".to_string()],
        false,
        Path::new("/resources"),
    )
    .expect("equals form");
    assert_eq!(equals.profile_dir, Path::new("/tmp/profile"));
    let empty = resolve_product_path(
        &["--pop-product".to_string(), "".to_string()],
        false,
        Path::new("/resources"),
    )
    .expect_err("empty value");
    assert_eq!(empty.code, ProductPathErrorCode::EmptyProductDir);

    let dir = temp_dir("product");
    fs::write(dir.join("product.json"), prompt_profile().to_string()).expect("write profile");
    let loaded = load_product_profile(
        &[
            "--pop-product".to_string(),
            dir.to_string_lossy().to_string(),
        ],
        false,
        Path::new("/unused"),
    )
    .expect("load prompt");
    assert_eq!(loaded.profile.id, "pop-harness");
    assert_eq!(loaded.profile_dir, dir);
    assert_eq!(loaded.source_path, dir.join("product.json"));
    let _ = fs::remove_dir_all(&dir);

    let missing_dir = temp_dir("product-missing");
    let unreadable = load_product_profile(
        &[
            "--pop-product".to_string(),
            missing_dir.to_string_lossy().to_string(),
        ],
        false,
        Path::new("/unused"),
    )
    .expect_err("unreadable");
    assert_eq!(unreadable.code, ProductLoadErrorCode::Unreadable);
    let _ = fs::remove_dir_all(&missing_dir);

    let bad_json_dir = temp_dir("product-json");
    fs::write(bad_json_dir.join("product.json"), "{ not json").expect("write bad");
    let invalid_json = load_product_profile(
        &[
            "--pop-product".to_string(),
            bad_json_dir.to_string_lossy().to_string(),
        ],
        false,
        Path::new("/unused"),
    )
    .expect_err("invalid json");
    assert_eq!(invalid_json.code, ProductLoadErrorCode::InvalidJson);
    let _ = fs::remove_dir_all(&bad_json_dir);

    let invalid_dir = temp_dir("product-invalid");
    let mut invalid = prompt_profile();
    invalid
        .as_object_mut()
        .expect("object")
        .insert("schema".to_string(), json!(2));
    invalid
        .as_object_mut()
        .expect("object")
        .insert("extra".to_string(), json!(true));
    fs::write(invalid_dir.join("product.json"), invalid.to_string()).expect("write invalid");
    let invalid_profile = load_product_profile(
        &[
            "--pop-product".to_string(),
            invalid_dir.to_string_lossy().to_string(),
        ],
        false,
        Path::new("/unused"),
    )
    .expect_err("invalid profile");
    assert_eq!(invalid_profile.code, ProductLoadErrorCode::InvalidProfile);
    assert!(invalid_profile.message.contains("extra"));
    assert!(invalid_profile.message.contains("schema"));
    let _ = fs::remove_dir_all(&invalid_dir);
}

#[test]
fn product_fixtures_load() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures");
    let prompt = load_product_profile_at_fixture(&dir.join("product-prompt.json"));
    assert_eq!(prompt.profile.product_name, "POP Harness");
    assert!(prompt.profile.server.local_enabled());
    let fixed = load_product_profile_at_fixture(&dir.join("product-fixed.json"));
    assert_eq!(fixed.profile.server.fixed_url(), Some("http://127.0.0.1:1"));
}

fn load_product_profile_at_fixture(
    path: &Path,
) -> poph_desktop_tauri_core::product::LoadedProductProfile {
    poph_desktop_tauri_core::product::load_product_profile_at_path(path).expect("fixture profile")
}

#[test]
fn variant_names_and_derived_profile() {
    let variant = Variant::parse(VARIANT_JSON).expect("variant json");
    assert_eq!(variant.name_suffix, " (Tauri)");
    assert_eq!(variant.executable_suffix, "-tauri");
    assert_eq!(variant.identifier_suffix, ".tauri");
    assert_eq!(variant.data_dir_suffix, "-tauri");
    let profile = validate_product_profile(&prompt_profile()).expect("profile");
    assert_eq!(variant.product_name(&profile), "POP Harness (Tauri)");
    assert_eq!(variant.executable_name(&profile), "pop-harness-tauri");
    assert_eq!(
        variant.identifier(&profile),
        "io.github.vallewillian-source.popharness.tauri"
    );
    assert_eq!(variant.data_dir_name(&profile), "pop-harness-tauri");
    assert_eq!(
        variant.desktop_file_name(&profile),
        "pop-harness-tauri.desktop"
    );
    let derived = variant.derived_profile(&profile);
    assert_eq!(derived.product_name, "POP Harness (Tauri)");
    assert_eq!(derived.executable_name, "pop-harness-tauri");
    assert_eq!(
        derived.app_id,
        "io.github.vallewillian-source.popharness.tauri"
    );
    assert_eq!(derived.id, "pop-harness");
    let default_variant = Variant::desktop_tauri();
    assert_eq!(default_variant, variant);
}

#[test]
fn pop_flag_parsing_cases() {
    let strings = |values: &[&str]| {
        values
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<String>>()
    };
    assert_eq!(
        parse_pop_user_data_arg(&strings(&[
            "app",
            "--pop-user-data=/tmp/profile-a",
            "--other"
        ])),
        Some(PathBuf::from("/tmp/profile-a"))
    );
    assert_eq!(
        parse_pop_user_data_arg(&strings(&["app", "--pop-user-data", "/tmp/profile-b"])),
        Some(PathBuf::from("/tmp/profile-b"))
    );
    assert_eq!(parse_pop_user_data_arg(&strings(&["app"])), None);
    assert_eq!(
        parse_pop_user_data_arg(&strings(&["app", "--pop-user-data="])),
        None
    );
    assert_eq!(
        parse_pop_user_data_arg(&strings(&["app", "--pop-user-data", "--flag"])),
        None
    );
    assert_eq!(
        parse_pop_server_data_arg(&strings(&[
            "app",
            "--pop-server-data=/tmp/server-a",
            "--other"
        ])),
        Some(PathBuf::from("/tmp/server-a"))
    );
    let both = strings(&[
        "app",
        "--pop-user-data=/tmp/profile-a",
        "--pop-server-data",
        "/tmp/server-b",
    ]);
    assert_eq!(
        parse_pop_server_data_arg(&both),
        Some(PathBuf::from("/tmp/server-b"))
    );
    assert_eq!(
        parse_pop_user_data_arg(&both),
        Some(PathBuf::from("/tmp/profile-a"))
    );
    assert_eq!(
        parse_pop_server_data_arg(&strings(&["app", "--pop-user-data=/tmp/profile-a"])),
        None
    );
    assert_eq!(
        parse_pop_server_data_arg(&strings(&["app", "--pop-server-data="])),
        None
    );
    assert_eq!(
        parse_pop_server_data_arg(&strings(&["app", "--pop-server-data", "--flag"])),
        None
    );
    assert_eq!(
        parse_pop_server_data_arg(&strings(&["app", "--pop-server-data", "  "])),
        None
    );
}

#[test]
fn settings_parse_and_migrate_cases() {
    assert_eq!(SETTINGS_SCHEMA, 2);
    assert_eq!(empty_settings().schema, 2);
    assert_eq!(empty_settings().server_kind, None);
    assert!(!default_local_settings().start_at_login);
    let valid = json!({
        "schema": 2,
        "server": "http://127.0.0.1:43123",
        "serverKind": "remote",
        "window": {"bounds": {"x": 10, "y": 20, "width": 1200, "height": 800}, "maximized": false},
        "local": {"startAtLogin": true, "keepRunning": true}
    });
    let parsed = parse_settings(&valid).expect("valid settings");
    assert_eq!(parsed.server.as_deref(), Some("http://127.0.0.1:43123"));
    assert_eq!(parsed.server_kind, Some(ServerKind::Remote));
    assert!(parsed.local.start_at_login);
    assert!(parsed.local.keep_running);

    let nulls = json!({
        "schema": 2, "server": null, "serverKind": null,
        "window": {"bounds": null, "maximized": true},
        "local": {"startAtLogin": false, "keepRunning": false}
    });
    assert!(parse_settings(&nulls).is_some());

    let local_kind = json!({
        "schema": 2, "server": "http://127.0.0.1:7480", "serverKind": "local",
        "window": {"bounds": null, "maximized": false},
        "local": {"startAtLogin": false, "keepRunning": true}
    });
    assert_eq!(
        parse_settings(&local_kind).expect("local kind").server_kind,
        Some(ServerKind::Local)
    );

    let legacy = json!({
        "schema": 1, "server": "http://127.0.0.1:43123",
        "window": {"bounds": {"x": 10, "y": 20, "width": 1200, "height": 800}, "maximized": false}
    });
    let migrated = parse_settings(&legacy).expect("migrated");
    assert_eq!(migrated.schema, 2);
    assert_eq!(migrated.server_kind, Some(ServerKind::Remote));
    assert_eq!(migrated.local, default_local_settings());
    assert_eq!(migrated.window.bounds.expect("bounds").width, 1200.0);

    let legacy_none =
        json!({"schema": 1, "server": null, "window": {"bounds": null, "maximized": true}});
    let migrated_none = parse_settings(&legacy_none).expect("migrated none");
    assert_eq!(migrated_none.server, None);
    assert_eq!(migrated_none.server_kind, None);
    assert!(migrated_none.window.maximized);

    let fixture_text = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/settings-schema1.json"),
    )
    .expect("fixture");
    let fixture_value: Value = serde_json::from_str(&fixture_text).expect("fixture json");
    assert_eq!(
        parse_settings(&fixture_value)
            .expect("fixture settings")
            .server_kind,
        Some(ServerKind::Remote)
    );
    let fixture_none_text = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/settings-schema1-no-server.json"),
    )
    .expect("fixture none");
    let fixture_none_value: Value =
        serde_json::from_str(&fixture_none_text).expect("fixture none json");
    assert_eq!(
        parse_settings(&fixture_none_value)
            .expect("fixture none settings")
            .server,
        None
    );
}

#[test]
fn settings_rejects_invalid_documents() {
    let valid = json!({
        "schema": 2, "server": "http://127.0.0.1:43123", "serverKind": "remote",
        "window": {"bounds": {"x": 10, "y": 20, "width": 1200, "height": 800}, "maximized": false},
        "local": {"startAtLogin": true, "keepRunning": true}
    });
    let mut cases: Vec<Value> = vec![
        Value::Null,
        json!([]),
        json!("settings"),
        json!({"schema": 3, "server": null, "serverKind": null, "window": {"bounds": null, "maximized": false}, "local": {"startAtLogin": false, "keepRunning": false}}),
        patched(valid.clone(), "server", json!("not a url")),
        patched(
            valid.clone(),
            "server",
            json!("http://127.0.0.1:43123/path"),
        ),
        patched(valid.clone(), "server", json!(42)),
        patched(valid.clone(), "serverKind", json!("other")),
        patched(valid.clone(), "serverKind", Value::Null),
        patched(valid.clone(), "window", Value::Null),
        patched(valid.clone(), "window", json!({"bounds": null})),
        patched(
            valid.clone(),
            "window",
            json!({"bounds": null, "maximized": "yes"}),
        ),
        patched(
            valid.clone(),
            "window",
            json!({"bounds": {"x": 0, "y": 0, "width": 0, "height": 100}, "maximized": false}),
        ),
        patched(
            valid.clone(),
            "window",
            json!({"bounds": {"x": 0, "y": 0, "width": 100, "height": 100, "extra": 1}, "maximized": false}),
        ),
        patched(valid.clone(), "local", Value::Null),
        patched(valid.clone(), "local", json!({"startAtLogin": true})),
        patched(
            valid.clone(),
            "local",
            json!({"startAtLogin": "yes", "keepRunning": true}),
        ),
        patched(
            valid.clone(),
            "local",
            json!({"startAtLogin": true, "keepRunning": true, "extra": true}),
        ),
        json!({"schema": 1, "server": "ftp://bad", "window": null}),
        json!({"schema": 1, "server": "http://127.0.0.1:43123", "window": {"bounds": null, "maximized": false}, "extra": true}),
    ];
    let mut extra = valid.clone();
    extra
        .as_object_mut()
        .expect("object")
        .insert("extra".to_string(), json!(true));
    cases.push(extra);
    let mut remote_none = valid.clone();
    remote_none
        .as_object_mut()
        .expect("object")
        .insert("server".to_string(), Value::Null);
    cases.push(remote_none);
    for case in cases {
        assert_eq!(parse_settings(&case), None, "{case}");
    }
}

#[test]
fn settings_store_atomic_permissions_and_rewrites() {
    let dir = temp_dir("settings");
    let file_path = dir.join("settings.json");
    let mut store = SettingsStore::new(file_path.clone());
    assert_eq!(store.load(), empty_settings());
    assert!(!file_path.exists());
    store
        .set_server(Some("https://harness.example.com"))
        .expect("set server");
    let raw: Value =
        serde_json::from_str(&fs::read_to_string(&file_path).expect("raw")).expect("raw json");
    assert_eq!(
        raw.get("server").and_then(|v| v.as_str()),
        Some("https://harness.example.com")
    );
    assert_eq!(
        raw.get("serverKind").and_then(|v| v.as_str()),
        Some("remote")
    );
    assert_eq!(
        raw.get("local")
            .and_then(|v| v.get("startAtLogin"))
            .and_then(|v| v.as_bool()),
        Some(false)
    );
    let entries: Vec<String> = fs::read_dir(&dir)
        .expect("read dir")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(entries, vec!["settings.json"]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let mode = fs::metadata(&file_path).expect("metadata").mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    store
        .set_window_state(WindowState {
            bounds: Some(poph_desktop_tauri_core::geometry::Rect {
                x: 5.0,
                y: 6.0,
                width: 1440.0,
                height: 900.0,
            }),
            maximized: true,
        })
        .expect("window state");
    let mut reloaded = SettingsStore::new(file_path.clone());
    let loaded = reloaded.load();
    assert_eq!(
        loaded.server.as_deref(),
        Some("https://harness.example.com")
    );
    assert!(loaded.window.maximized);
    assert_eq!(loaded.window.bounds.expect("bounds").width, 1440.0);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn settings_store_migration_corrupt_and_kind_switches() {
    let dir = temp_dir("settings-migrate");
    let file_path = dir.join("settings.json");
    fs::write(
        &file_path,
        json!({
            "schema": 1, "server": "http://127.0.0.1:43123",
            "window": {"bounds": {"x": 10, "y": 20, "width": 1200, "height": 800}, "maximized": false}
        })
        .to_string(),
    )
    .expect("write legacy");
    let mut store = SettingsStore::new(file_path.clone());
    let migrated = store.load();
    assert_eq!(migrated.server_kind, Some(ServerKind::Remote));
    let raw: Value =
        serde_json::from_str(&fs::read_to_string(&file_path).expect("raw")).expect("raw json");
    assert_eq!(raw.get("schema").and_then(|v| v.as_u64()), Some(2));
    assert_eq!(
        raw.get("serverKind").and_then(|v| v.as_str()),
        Some("remote")
    );

    fs::write(&file_path, "{ broken").expect("write corrupt");
    let mut corrupt_store = SettingsStore::new(file_path.clone());
    assert_eq!(corrupt_store.load(), empty_settings());
    let rewritten: Value =
        serde_json::from_str(&fs::read_to_string(&file_path).expect("raw")).expect("raw json");
    assert_eq!(rewritten.get("schema").and_then(|v| v.as_u64()), Some(2));

    let mut kind_store = SettingsStore::new(dir.join("kind.json"));
    kind_store
        .set_server(Some("http://127.0.0.1:43123"))
        .expect("set server");
    let local = kind_store
        .set_server_kind(Some(ServerKind::Local))
        .expect("local kind");
    assert_eq!(local.server, None);
    assert_eq!(local.server_kind, Some(ServerKind::Local));
    let cleared = kind_store.set_server_kind(None).expect("clear kind");
    assert_eq!(cleared.server_kind, None);
    kind_store
        .set_server(Some("http://127.0.0.1:43123"))
        .expect("set again");
    let remote = kind_store
        .set_server_kind(Some(ServerKind::Remote))
        .expect("remote kind");
    assert_eq!(remote.server.as_deref(), Some("http://127.0.0.1:43123"));
    let empty_kind_store = SettingsStore::new(dir.join("kind-empty.json"));
    let mut empty_store = empty_kind_store;
    let remote_without = empty_store
        .set_server_kind(Some(ServerKind::Remote))
        .expect("remote without server");
    assert_eq!(remote_without.server, None);
    assert_eq!(remote_without.server_kind, None);

    let mut reject_store = SettingsStore::new(dir.join("reject.json"));
    reject_store.load();
    assert!(
        reject_store
            .set_server(Some("http://127.0.0.1:43123/console"))
            .is_err()
    );
    assert!(reject_store.set_server(Some("ftp://127.0.0.1")).is_err());
    assert!(
        reject_store
            .set_server(Some("https://example.org:0"))
            .is_err()
    );
    assert!(
        reject_store
            .set_server(Some("https://example.org/"))
            .is_err()
    );
    assert!(
        reject_store
            .set_window_state(WindowState {
                bounds: Some(Rect {
                    x: f64::INFINITY,
                    y: 0.0,
                    width: 100.0,
                    height: 100.0,
                }),
                maximized: false,
            })
            .is_err()
    );
    assert!(
        reject_store
            .set_window_state(WindowState {
                bounds: Some(Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 0.0,
                    height: 100.0,
                }),
                maximized: false,
            })
            .is_err()
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn url_normalization_accepted_cases() {
    let accepted: Vec<(&str, &str, Option<ServerInputWarning>)> = vec![
        ("localhost", "http://localhost", None),
        ("localhost:8080", "http://localhost:8080", None),
        ("  localhost:8080  ", "http://localhost:8080", None),
        ("localhost:1", "http://localhost:1", None),
        ("localhost:65535", "http://localhost:65535", None),
        ("localhost:8080/", "http://localhost:8080", None),
        ("127.0.0.1", "http://127.0.0.1", None),
        ("127.0.0.1:18491", "http://127.0.0.1:18491", None),
        ("127.0.0.1:18491/", "http://127.0.0.1:18491", None),
        ("[::1]", "http://[::1]", None),
        ("[::1]:18491", "http://[::1]:18491", None),
        ("[::1]:18491/", "http://[::1]:18491", None),
        (
            "192.168.0.10:8080",
            "http://192.168.0.10:8080",
            Some(ServerInputWarning::InsecureHttp),
        ),
        (
            "10.0.0.5",
            "http://10.0.0.5",
            Some(ServerInputWarning::InsecureHttp),
        ),
        (
            "172.20.1.1:9000",
            "http://172.20.1.1:9000",
            Some(ServerInputWarning::InsecureHttp),
        ),
        (
            "169.254.1.2",
            "http://169.254.1.2",
            Some(ServerInputWarning::InsecureHttp),
        ),
        (
            "100.64.0.1",
            "http://100.64.0.1",
            Some(ServerInputWarning::InsecureHttp),
        ),
        (
            "[fd00::1]:8080",
            "http://[fd00::1]:8080",
            Some(ServerInputWarning::InsecureHttp),
        ),
        (
            "[fe80::1]",
            "http://[fe80::1]",
            Some(ServerInputWarning::InsecureHttp),
        ),
        ("example.com", "https://example.com", None),
        ("example.com:8443", "https://example.com:8443", None),
        ("EXAMPLE.COM", "https://example.com", None),
        ("sub.example.com:8443", "https://sub.example.com:8443", None),
        ("https://example.com", "https://example.com", None),
        ("HTTPS://Example.COM:443/", "https://example.com", None),
        ("http://localhost:8080/", "http://localhost:8080", None),
        ("http://127.0.0.1:18491", "http://127.0.0.1:18491", None),
        ("https://127.0.0.1:18491", "https://127.0.0.1:18491", None),
        (
            "http://192.168.1.20:8080",
            "http://192.168.1.20:8080",
            Some(ServerInputWarning::InsecureHttp),
        ),
        (
            "http://example.com",
            "http://example.com",
            Some(ServerInputWarning::InsecureHttp),
        ),
        (
            "HTTP://Example.COM",
            "http://example.com",
            Some(ServerInputWarning::InsecureHttp),
        ),
        ("8.8.8.8", "https://8.8.8.8", None),
        ("172.32.0.1", "https://172.32.0.1", None),
        ("my-server:9000", "https://my-server:9000", None),
        ("http://localhost", "http://localhost", None),
    ];
    for (input, origin, warning) in accepted {
        assert_eq!(
            normalize_server_input(input),
            NormalizeServerInputResult::Ok {
                origin: origin.to_string(),
                warning,
            },
            "{input}"
        );
    }
}

#[test]
fn url_normalization_refused_cases() {
    let refused: Vec<(&str, &str)> = vec![
        ("", "empty"),
        ("   ", "empty"),
        ("local host", "invalid_input"),
        ("http://exa mple.com", "invalid_input"),
        ("ftp://example.com", "invalid_scheme"),
        ("ws://example.com", "invalid_scheme"),
        ("file:///etc/passwd", "invalid_scheme"),
        ("http://example.com/path", "path_not_allowed"),
        ("example.com/path", "path_not_allowed"),
        ("http://example.com//", "path_not_allowed"),
        ("http://example.com/./", "path_not_allowed"),
        ("http://example.com/?q=1", "query_not_allowed"),
        ("example.com?q=1", "query_not_allowed"),
        ("http://example.com/#frag", "fragment_not_allowed"),
        ("example.com#frag", "fragment_not_allowed"),
        ("http://user:pass@example.com", "credentials_not_allowed"),
        ("user@example.com", "credentials_not_allowed"),
        ("http://", "invalid_host"),
        ("http://:8080", "invalid_host"),
        ("http://[::1", "invalid_host"),
        ("http://[zz::1]", "invalid_host"),
        ("http://999.1.1.1", "invalid_host"),
        ("http://example..com", "invalid_host"),
        ("http://-example.com", "invalid_host"),
        ("::1", "invalid_host"),
        ("localhost:0", "invalid_port"),
        ("localhost:65536", "invalid_port"),
        ("localhost:abc", "invalid_port"),
        ("localhost:", "invalid_port"),
        ("http://localhost:99999", "invalid_port"),
        ("http://example.com:port", "invalid_port"),
    ];
    for (input, code) in refused {
        match normalize_server_input(input) {
            NormalizeServerInputResult::Err(actual) => assert_eq!(actual.as_str(), code, "{input}"),
            NormalizeServerInputResult::Ok { origin, .. } => {
                panic!("{input} unexpectedly ok {origin}")
            }
        }
    }
    assert_eq!(
        normalize_server_input("https://example.com"),
        NormalizeServerInputResult::Ok {
            origin: "https://example.com".to_string(),
            warning: None,
        }
    );
}

struct ScriptedClient {
    responses: RefCell<VecDeque<Result<HttpResponse, HttpError>>>,
    seen: RefCell<Vec<(String, Duration)>>,
}

impl ScriptedClient {
    fn new(responses: Vec<Result<HttpResponse, HttpError>>) -> Self {
        Self {
            responses: RefCell::new(responses.into_iter().collect()),
            seen: RefCell::new(Vec::new()),
        }
    }

    fn urls(&self) -> Vec<String> {
        self.seen
            .borrow()
            .iter()
            .map(|(url, _)| url.clone())
            .collect()
    }
}

impl HttpClient for ScriptedClient {
    fn get(&self, url: &str, timeout: Duration) -> Result<HttpResponse, HttpError> {
        self.seen.borrow_mut().push((url.to_string(), timeout));
        self.responses
            .borrow_mut()
            .pop_front()
            .unwrap_or_else(|| Err(HttpError::new(HttpErrorKind::Other, "unexpected fetch")))
    }
}

fn ok_responses() -> Vec<Result<HttpResponse, HttpError>> {
    vec![
        Ok(HttpResponse { status: 200, body: "ok".to_string() }),
        Ok(HttpResponse {
            status: 200,
            body: json!({"product_name": "POP Harness", "login_url": "https://auth.example.com/login?return=x"}).to_string(),
        }),
    ]
}

#[test]
fn probe_accepts_harness_and_rejects_invalid_origin() {
    let client = ScriptedClient::new(ok_responses());
    let result = probe_server("https://harness.example.com", &client);
    assert_eq!(
        result,
        ProbeResult::Ok(poph_desktop_tauri_core::probe::ProbeSuccess {
            product_name: "POP Harness".to_string(),
            login_url: "https://auth.example.com/login?return=x".to_string(),
        })
    );
    assert_eq!(
        client.urls(),
        vec![
            "https://harness.example.com/healthz".to_string(),
            "https://harness.example.com/admin/v1/ui-config".to_string(),
        ]
    );
    assert_eq!(client.seen.borrow()[0].1, Duration::from_millis(5_000));

    let empty_client = ScriptedClient::new(vec![]);
    assert_eq!(
        probe_server("not-an-origin", &empty_client).code(),
        Some(ProbeErrorCode::InvalidAddress)
    );
    assert_eq!(
        probe_server("http://127.0.0.1:43123/path", &empty_client).code(),
        Some(ProbeErrorCode::InvalidAddress)
    );
    assert!(empty_client.urls().is_empty());
}

#[test]
fn probe_error_code_cases() {
    let missing_login = ScriptedClient::new(vec![
        Ok(HttpResponse {
            status: 200,
            body: "ok".to_string(),
        }),
        Ok(HttpResponse {
            status: 200,
            body: json!({"product_name": "Console"}).to_string(),
        }),
    ]);
    assert_eq!(
        probe_server("http://127.0.0.1:43123", &missing_login),
        ProbeResult::Ok(poph_desktop_tauri_core::probe::ProbeSuccess {
            product_name: "Console".to_string(),
            login_url: String::new(),
        })
    );

    let health_404 = ScriptedClient::new(vec![Ok(HttpResponse {
        status: 404,
        body: "missing".to_string(),
    })]);
    assert_eq!(
        probe_server("http://127.0.0.1:43123", &health_404).code(),
        Some(ProbeErrorCode::NotHarness)
    );

    let config_404 = ScriptedClient::new(vec![
        Ok(HttpResponse {
            status: 200,
            body: "ok".to_string(),
        }),
        Ok(HttpResponse {
            status: 404,
            body: "missing".to_string(),
        }),
    ]);
    assert_eq!(
        probe_server("http://127.0.0.1:43123", &config_404).code(),
        Some(ProbeErrorCode::NotHarness)
    );

    let html = ScriptedClient::new(vec![
        Ok(HttpResponse {
            status: 200,
            body: "ok".to_string(),
        }),
        Ok(HttpResponse {
            status: 200,
            body: "<html>hello</html>".to_string(),
        }),
    ]);
    assert_eq!(
        probe_server("http://127.0.0.1:43123", &html).code(),
        Some(ProbeErrorCode::NotHarness)
    );

    for body in [
        "[]",
        "{\"login_url\":\"\"}",
        "{\"product_name\":42}",
        "{\"product_name\":null}",
    ] {
        let client = ScriptedClient::new(vec![
            Ok(HttpResponse {
                status: 200,
                body: "ok".to_string(),
            }),
            Ok(HttpResponse {
                status: 200,
                body: body.to_string(),
            }),
        ]);
        assert_eq!(
            probe_server("http://127.0.0.1:43123", &client).code(),
            Some(ProbeErrorCode::InvalidResponse),
            "{body}"
        );
    }

    let refused = ScriptedClient::new(vec![Err(HttpError::with_code(
        HttpErrorKind::Unreachable,
        "ECONNREFUSED",
        "fetch failed",
    ))]);
    assert_eq!(
        probe_server("http://127.0.0.1:43123", &refused).code(),
        Some(ProbeErrorCode::Unreachable)
    );

    let cert = ScriptedClient::new(vec![Err(HttpError::with_code(
        HttpErrorKind::Other,
        "CERT_HAS_EXPIRED",
        "request failed",
    ))]);
    assert_eq!(
        probe_server("https://harness.example.com", &cert).code(),
        Some(ProbeErrorCode::TlsError)
    );

    let cert_message = ScriptedClient::new(vec![Err(HttpError::new(
        HttpErrorKind::Other,
        "net::ERR_CERT_AUTHORITY_INVALID",
    ))]);
    assert_eq!(
        probe_server("https://harness.example.com", &cert_message).code(),
        Some(ProbeErrorCode::TlsError)
    );

    let hanging = ScriptedClient::new(vec![Err(HttpError::new(
        HttpErrorKind::Timeout,
        "operation timed out",
    ))]);
    assert_eq!(
        probe_server_with_timeout(
            "http://127.0.0.1:43123",
            &hanging,
            Duration::from_millis(25)
        )
        .code(),
        Some(ProbeErrorCode::Timeout)
    );
    assert_eq!(hanging.seen.borrow()[0].1, Duration::from_millis(25));

    let second_fails = ScriptedClient::new(vec![
        Ok(HttpResponse {
            status: 200,
            body: "ok".to_string(),
        }),
        Err(HttpError::with_code(
            HttpErrorKind::Unreachable,
            "ECONNRESET",
            "reset",
        )),
    ]);
    assert_eq!(
        probe_server("http://127.0.0.1:43123", &second_fails).code(),
        Some(ProbeErrorCode::Unreachable)
    );
}

#[test]
fn probe_classify_and_login_origin_cases() {
    assert_eq!(
        classify_probe_error_parts(HttpErrorKind::Timeout, None, "aborted"),
        ProbeErrorCode::Timeout
    );
    assert_eq!(
        classify_probe_error_parts(HttpErrorKind::Other, Some("ETIMEDOUT"), ""),
        ProbeErrorCode::Timeout
    );
    assert_eq!(
        classify_probe_error_parts(
            HttpErrorKind::Other,
            Some("ERR_TLS_CERT_ALTNAME_INVALID"),
            ""
        ),
        ProbeErrorCode::TlsError
    );
    assert_eq!(
        classify_probe_error(&HttpError::new(
            HttpErrorKind::Other,
            "self signed certificate"
        )),
        ProbeErrorCode::TlsError
    );
    assert_eq!(
        classify_probe_error(&HttpError::new(
            HttpErrorKind::Other,
            "net::ERR_CERT_AUTHORITY_INVALID"
        )),
        ProbeErrorCode::TlsError
    );
    assert_eq!(
        classify_probe_error(&HttpError::new(
            HttpErrorKind::Other,
            "net::ERR_SSL_PROTOCOL_ERROR"
        )),
        ProbeErrorCode::TlsError
    );
    assert_eq!(
        classify_probe_error_parts(HttpErrorKind::Unreachable, Some("ENOTFOUND"), ""),
        ProbeErrorCode::Unreachable
    );
    assert_eq!(
        classify_probe_error(&HttpError::new(HttpErrorKind::Other, "boom")),
        ProbeErrorCode::Unreachable
    );

    assert_eq!(
        login_url_origin("https://auth.example.com/login?return=%2F").as_deref(),
        Some("https://auth.example.com")
    );
    assert_eq!(
        login_url_origin("http://127.0.0.1:43124/v1/auth").as_deref(),
        Some("http://127.0.0.1:43124")
    );
    assert_eq!(
        login_url_origin("https://auth.example.com:8443/").as_deref(),
        Some("https://auth.example.com:8443")
    );
    for input in [
        "",
        "   ",
        "/relative/login",
        "javascript:alert(1)",
        "ftp://auth.example.com",
        "https://user:pass@auth.example.com",
        "not a url",
    ] {
        assert_eq!(login_url_origin(input), None, "{input}");
    }
}

#[test]
fn geometry_cases() {
    let primary = Rect {
        x: 0.0,
        y: 0.0,
        width: 1920.0,
        height: 1080.0,
    };
    let secondary = Rect {
        x: 1920.0,
        y: 0.0,
        width: 1280.0,
        height: 1024.0,
    };
    assert_eq!(
        normalize_window_bounds(&json!({"x": 1, "y": 2, "width": 1000, "height": 700})),
        Some(Rect {
            x: 1.0,
            y: 2.0,
            width: 1000.0,
            height: 700.0
        })
    );
    assert_eq!(
        normalize_window_bounds(&json!({"x": 1, "y": 2, "width": 0, "height": 700})),
        None
    );
    assert_eq!(normalize_window_bounds(&Value::Null), None);
    assert_eq!(normalize_window_bounds(&json!([])), None);
    assert_eq!(
        restore_window_bounds(
            &json!({"x": 100, "y": 100, "width": 1200, "height": 800}),
            &[primary]
        ),
        Some(Rect {
            x: 100.0,
            y: 100.0,
            width: 1200.0,
            height: 800.0
        })
    );
    assert_eq!(
        restore_window_bounds(
            &json!({"x": 100, "y": 100, "width": 500, "height": 300}),
            &[primary]
        ),
        Some(Rect {
            x: 100.0,
            y: 100.0,
            width: 960.0,
            height: 640.0
        })
    );
    assert_eq!(
        restore_window_bounds(
            &json!({"x": 2000, "y": 100, "width": 1000, "height": 700}),
            &[primary, secondary]
        ),
        Some(Rect {
            x: 2000.0,
            y: 100.0,
            width: 1000.0,
            height: 700.0
        })
    );
    assert_eq!(
        restore_window_bounds(
            &json!({"x": -5000, "y": -5000, "width": 1200, "height": 800}),
            &[primary]
        ),
        None
    );
    assert_eq!(
        restore_window_bounds(
            &json!({"x": 5000, "y": 100, "width": 1000, "height": 700}),
            &[primary]
        ),
        None
    );
    assert_eq!(
        restore_window_bounds(
            &json!({"x": -950, "y": 100, "width": 1000, "height": 700}),
            &[primary]
        ),
        None
    );
    assert_eq!(restore_window_bounds(&Value::Null, &[primary]), None);
    assert!(!is_bounds_visible(
        &Rect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 50.0
        },
        &[]
    ));
    assert_eq!(
        default_window_bounds(Some(&primary)),
        Rect {
            x: 240.0,
            y: 90.0,
            width: 1440.0,
            height: 900.0
        }
    );
    assert_eq!(
        default_window_bounds(Some(&Rect {
            x: 0.0,
            y: 0.0,
            width: 1280.0,
            height: 720.0
        })),
        Rect {
            x: 0.0,
            y: 0.0,
            width: 1280.0,
            height: 720.0
        }
    );
    assert_eq!(
        default_window_bounds(None),
        Rect {
            x: 0.0,
            y: 0.0,
            width: 1440.0,
            height: 900.0
        }
    );
    assert_eq!(
        choose_initial_bounds(
            &json!({"x": 10, "y": 10, "width": 1000, "height": 700}),
            &[primary],
            Some(&primary)
        ),
        Rect {
            x: 10.0,
            y: 10.0,
            width: 1000.0,
            height: 700.0
        }
    );
    assert_eq!(
        choose_initial_bounds(&Value::Null, &[primary], Some(&primary)),
        Rect {
            x: 240.0,
            y: 90.0,
            width: 1440.0,
            height: 900.0
        }
    );
}

#[test]
fn locale_cases() {
    let cases = [
        ("pt-BR", Locale::PtBr),
        ("pt-PT", Locale::PtBr),
        ("pt", Locale::PtBr),
        ("PT-br", Locale::PtBr),
        ("en-US", Locale::EnUs),
        ("es-ES", Locale::EnUs),
        ("", Locale::EnUs),
        ("  pt-BR  ", Locale::PtBr),
    ];
    for (input, expected) in cases {
        assert_eq!(resolve_locale(input), expected, "{input}");
        assert_eq!(
            expected.as_str(),
            if expected == Locale::PtBr {
                "pt-BR"
            } else {
                "en-US"
            }
        );
    }
}
