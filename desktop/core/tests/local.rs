use poph_desktop_tauri_core::local::binaries::{
    BinaryResolution, BinarySource, DEV_BINARY_DIR_ENV, DEV_BINARY_ENV, DEV_EXTRACTOR_ENV,
    ResolveBinariesInput, resolve_server_binaries,
};
use poph_desktop_tauri_core::local::child_env::{
    CIPHER_KEY_ENV, ChildEnvError, ChildEnvSecrets, LlmKeySecret, build_child_env,
};
use poph_desktop_tauri_core::local::config_file::{
    PophTomlInput, render_poph_toml, toml_string, write_poph_toml,
};
use poph_desktop_tauri_core::local::paths::{
    ServerDirOptions, ServerPlatform, build_server_paths, extractor_binary_name,
    parse_pop_server_data_arg, parse_pop_user_data_arg, resolve_server_dir, resolve_server_paths,
    resolve_user_data_dir, server_binary_name,
};
use poph_desktop_tauri_core::local::port::{
    DEFAULT_SERVER_PORT, FAILOVER_PORT_END, FAILOVER_PORT_START, FORBIDDEN_PORTS, PortProbe,
    PortSelection, candidate_ports, choose_port, is_allowed_port, is_port_free,
    is_port_free_number,
};
use poph_desktop_tauri_core::local::state::{
    read_local_server_state, read_state_file_strict, write_local_server_state,
};
use poph_desktop_tauri_core::local::types::{
    DEFAULT_GLOBAL_TOKEN_LABEL, DEFAULT_LLM_KEY_ENV, LlmProviderInput, LocalServerEnv,
    LocalServerState, LocalServerStatus, PROVISION_STEP_IDS, ProvisionStepId,
    empty_local_server_state,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

fn env_map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
        .collect()
}

fn fixture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name);
    fs::read_to_string(path).expect("fixture must exist")
}

fn temp_dir(tag: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!(
        "poph-tauri-core-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    fs::create_dir_all(&base).expect("temp dir");
    base
}

#[cfg(unix)]
fn file_mode(path: &std::path::Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).expect("metadata").permissions().mode() & 0o777
}

fn no_env(_name: &str) -> Option<String> {
    None
}

const IDENTIFIER: &str = "io.github.vallewillian-source.popharness";

#[test]
fn paths_use_xdg_data_home_with_identifier() {
    let env = env_map(&[("XDG_DATA_HOME", "/home/user/.local/share")]);
    let get = |name: &str| env.get(name).cloned();
    let options = ServerDirOptions::new(ServerPlatform::Linux, "/home/user", &get, IDENTIFIER);
    assert_eq!(
        resolve_server_dir(&options),
        "/home/user/.local/share/io.github.vallewillian-source.popharness/server"
    );
}

#[test]
fn paths_fall_back_without_xdg_data_home() {
    let options = ServerDirOptions::new(ServerPlatform::Linux, "/home/user", &no_env, IDENTIFIER);
    assert_eq!(
        resolve_server_dir(&options),
        "/home/user/.local/share/io.github.vallewillian-source.popharness/server"
    );
    let blank = env_map(&[("XDG_DATA_HOME", "  ")]);
    let get_blank = |name: &str| blank.get(name).cloned();
    let options_blank =
        ServerDirOptions::new(ServerPlatform::Linux, "/home/user", &get_blank, IDENTIFIER);
    assert_eq!(
        resolve_server_dir(&options_blank),
        "/home/user/.local/share/io.github.vallewillian-source.popharness/server"
    );
}

#[test]
fn paths_macos_and_windows_use_identifier() {
    let mac = ServerDirOptions::new(ServerPlatform::Macos, "/Users/user", &no_env, IDENTIFIER);
    assert_eq!(
        resolve_server_dir(&mac),
        "/Users/user/Library/Application Support/io.github.vallewillian-source.popharness/server"
    );
    let win_env = env_map(&[("LOCALAPPDATA", "C:\\Users\\user\\AppData\\Local")]);
    let get_win = |name: &str| win_env.get(name).cloned();
    let win = ServerDirOptions::new(
        ServerPlatform::Windows,
        "C:\\Users\\user",
        &get_win,
        IDENTIFIER,
    );
    assert_eq!(
        resolve_server_dir(&win),
        "C:\\Users\\user\\AppData\\Local\\io.github.vallewillian-source.popharness\\server"
    );
    let win_fallback = ServerDirOptions::new(
        ServerPlatform::Windows,
        "C:\\Users\\user",
        &no_env,
        IDENTIFIER,
    );
    assert_eq!(
        resolve_server_dir(&win_fallback),
        "C:\\Users\\user\\AppData\\Local\\io.github.vallewillian-source.popharness\\server"
    );
}

#[test]
fn windows_server_dir_is_not_inside_product_name_folder() {
    let win_env = env_map(&[("LOCALAPPDATA", "C:\\Users\\user\\AppData\\Local")]);
    let get_win = |name: &str| win_env.get(name).cloned();
    let win = ServerDirOptions::new(
        ServerPlatform::Windows,
        "C:\\Users\\user",
        &get_win,
        IDENTIFIER,
    );
    let resolved = resolve_server_dir(&win);
    assert!(!resolved.starts_with("C:\\Users\\user\\AppData\\Local\\POP Harness\\"));
    assert!(!resolved.starts_with("C:\\Users\\user\\AppData\\Local\\POP Harness"));
}

#[test]
fn user_data_dirs_come_from_identifier() {
    assert_eq!(
        resolve_user_data_dir(
            ServerPlatform::Linux,
            "/home/user",
            &no_env,
            None,
            IDENTIFIER,
            "/work"
        ),
        "/home/user/.config/io.github.vallewillian-source.popharness"
    );
    assert_eq!(
        resolve_user_data_dir(
            ServerPlatform::Macos,
            "/Users/user",
            &no_env,
            None,
            IDENTIFIER,
            "/work"
        ),
        "/Users/user/Library/Application Support/io.github.vallewillian-source.popharness"
    );
    assert_eq!(
        resolve_user_data_dir(
            ServerPlatform::Windows,
            "C:\\Users\\user",
            &no_env,
            None,
            IDENTIFIER,
            "C:\\work"
        ),
        "C:\\Users\\user\\AppData\\Roaming\\io.github.vallewillian-source.popharness"
    );
}

#[test]
fn paths_honour_override_and_ignore_blank() {
    let mut options =
        ServerDirOptions::new(ServerPlatform::Linux, "/home/user", &no_env, IDENTIFIER);
    options.current_dir = "/work";
    options.override_dir = Some("/tmp/srv");
    assert_eq!(resolve_server_dir(&options), "/tmp/srv");
    options.override_dir = Some(" ");
    assert_eq!(
        resolve_server_dir(&options),
        "/home/user/.local/share/io.github.vallewillian-source.popharness/server"
    );
    options.override_dir = Some("relative/srv");
    assert_eq!(resolve_server_dir(&options), "/work/relative/srv");
}

#[test]
fn binary_names_and_build_paths() {
    assert_eq!(server_binary_name(ServerPlatform::Windows), "poph.exe");
    assert_eq!(
        extractor_binary_name(ServerPlatform::Windows),
        "poph-extractor.exe"
    );
    assert_eq!(server_binary_name(ServerPlatform::Linux), "poph");
    assert_eq!(
        extractor_binary_name(ServerPlatform::Linux),
        "poph-extractor"
    );
    let posix = build_server_paths("/srv", ServerPlatform::Linux);
    assert_eq!(posix.data_dir, "/srv/data");
    assert_eq!(posix.config_path, "/srv/poph.toml");
    assert_eq!(posix.state_path, "/srv/state.json");
    assert_eq!(posix.secrets_path, "/srv/secrets.bin");
    assert_eq!(posix.logs_dir, "/srv/logs");
    assert_eq!(posix.log_path, "/srv/logs/poph.log");
    let win = build_server_paths("C:\\srv", ServerPlatform::Windows);
    assert_eq!(win.data_dir, "C:\\srv\\data");
    assert_eq!(win.log_path, "C:\\srv\\logs\\poph.log");
    let mac = ServerDirOptions::new(ServerPlatform::Macos, "/Users/user", &no_env, IDENTIFIER);
    let resolved = resolve_server_paths(&mac);
    assert_eq!(
        resolved.config_path,
        "/Users/user/Library/Application Support/io.github.vallewillian-source.popharness/server/poph.toml"
    );
}

#[test]
fn argv_dir_parsing_accepts_equals_and_split_forms() {
    assert_eq!(
        parse_pop_user_data_arg(
            &["app", "--pop-user-data=/tmp/profile-a", "--other"],
            ServerPlatform::Linux,
            "/work"
        ),
        Some("/tmp/profile-a".to_string())
    );
    assert_eq!(
        parse_pop_user_data_arg(
            &["app", "--pop-user-data", "/tmp/profile-b"],
            ServerPlatform::Linux,
            "/work"
        ),
        Some("/tmp/profile-b".to_string())
    );
    assert_eq!(
        parse_pop_user_data_arg(&["app", "--pop-user-data="], ServerPlatform::Linux, "/work"),
        None
    );
    assert_eq!(
        parse_pop_user_data_arg(
            &["app", "--pop-user-data", "--flag"],
            ServerPlatform::Linux,
            "/work"
        ),
        None
    );
    assert_eq!(
        parse_pop_server_data_arg(
            &[
                "app",
                "--pop-user-data=/tmp/profile-a",
                "--pop-server-data",
                "/tmp/server-b"
            ],
            ServerPlatform::Linux,
            "/work"
        ),
        Some("/tmp/server-b".to_string())
    );
    assert_eq!(
        parse_pop_server_data_arg(
            &["app", "--pop-user-data=/tmp/profile-a"],
            ServerPlatform::Linux,
            "/work"
        ),
        None
    );
    assert_eq!(
        parse_pop_server_data_arg(
            &["app", "--pop-server-data", "  "],
            ServerPlatform::Linux,
            "/work"
        ),
        None
    );
}

#[test]
fn port_rules_and_forbidden_list() {
    assert_eq!(DEFAULT_SERVER_PORT, 7480);
    assert_eq!(FAILOVER_PORT_START, 7481);
    assert_eq!(FAILOVER_PORT_END, 7499);
    for port in [
        8098u32, 8110, 18491, 18493, 18495, 18496, 18795, 18796, 18797, 5232, 8081, 8045, 9000,
        9001, 5432, 6379,
    ] {
        assert!(FORBIDDEN_PORTS.contains(&(port as u16)));
        assert!(!is_allowed_port(port));
    }
    assert!(is_allowed_port(7480));
    assert!(is_allowed_port(7499));
    assert!(is_allowed_port(1024));
    assert!(is_allowed_port(65535));
    assert!(!is_allowed_port(1023));
    assert!(!is_allowed_port(65536));
    assert!(!is_allowed_port(0));
}

#[test]
fn candidate_ports_order_and_filtering() {
    let expected: Vec<u16> = (7480..=7499).collect();
    assert_eq!(candidate_ports(None), expected);
    let mut preferred_expected = vec![7485u16, 7480];
    preferred_expected.extend((7481..=7499).filter(|port| *port != 7485));
    assert_eq!(candidate_ports(Some(7485)), preferred_expected);
    let forbidden_first = candidate_ports(Some(18491));
    assert_eq!(forbidden_first[0], 7480);
    assert!(!forbidden_first.contains(&18491));
    for port in FORBIDDEN_PORTS {
        assert!(!candidate_ports(None).contains(port));
    }
}

struct FixedProbe {
    busy: Vec<u16>,
}

impl PortProbe for FixedProbe {
    fn is_port_free(&self, port: u16) -> bool {
        !self.busy.contains(&port)
    }
}

#[test]
fn choose_port_failover_and_exhaustion() {
    let free = FixedProbe { busy: Vec::new() };
    assert_eq!(choose_port(None, &free), PortSelection::Free { port: 7480 });
    let busy = FixedProbe {
        busy: vec![7480, 7481, 7482],
    };
    assert_eq!(choose_port(None, &busy), PortSelection::Free { port: 7483 });
    let preferred_busy = FixedProbe { busy: vec![7490] };
    assert_eq!(
        choose_port(Some(7490), &preferred_busy),
        PortSelection::Free { port: 7480 }
    );
    let all_busy = FixedProbe {
        busy: (7480..=7499).collect(),
    };
    let exhausted = choose_port(None, &all_busy);
    assert_eq!(exhausted.code(), Some("no_free_port"));
    assert_eq!(
        exhausted.message(),
        Some("no free port available between 7480 and 7499")
    );
}

#[test]
fn std_probe_detects_bound_and_free_ports() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    assert!(!is_port_free(port));
    drop(listener);
    assert!(is_port_free(port));
    assert!(!is_port_free_number(0));
    assert!(!is_port_free_number(70000));
}

fn secrets(cipher: &str) -> ChildEnvSecrets {
    ChildEnvSecrets {
        cipher_key: cipher.to_string(),
        llm_key: None,
    }
}

#[test]
fn child_env_copies_only_posix_allowlist() {
    let parent = env_map(&[
        ("PATH", "/usr/bin"),
        ("HOME", "/home/user"),
        ("TMPDIR", "/tmp/user"),
        ("TMP", "/tmp"),
        ("TEMP", "/tmp-a"),
        ("LANG", "C.UTF-8"),
        ("LC_ALL", "C.UTF-8"),
        ("NODE_OPTIONS", "--require evil"),
        ("RUST_BACKTRACE", "1"),
        ("RANDOM_SECRET", "nope"),
        ("USERPROFILE", "C:\\Users\\user"),
        ("EMPTY", ""),
    ]);
    let env = build_child_env(&parent, ServerPlatform::Linux, &secrets("cipher-key-value"))
        .expect("child env");
    let mut expected = env_map(&[
        ("PATH", "/usr/bin"),
        ("HOME", "/home/user"),
        ("TMPDIR", "/tmp/user"),
        ("TMP", "/tmp"),
        ("TEMP", "/tmp-a"),
        ("LANG", "C.UTF-8"),
        ("LC_ALL", "C.UTF-8"),
        (CIPHER_KEY_ENV, "cipher-key-value"),
    ]);
    assert_eq!(env, expected);
    expected.insert("PATH".to_string(), "/changed".to_string());
    assert_eq!(parent.get("PATH").map(|v| v.as_str()), Some("/usr/bin"));
}

#[test]
fn child_env_windows_allowlist_and_llm_key() {
    let parent = env_map(&[
        ("PATH", "C:\\Windows\\System32"),
        ("USERPROFILE", "C:\\Users\\user"),
        ("HOME", "/home/user"),
        ("LOCALAPPDATA", "C:\\Users\\user\\AppData\\Local"),
        ("APPDATA", "C:\\Users\\user\\AppData\\Roaming"),
        ("TEMP", "C:\\Temp"),
        ("TMP", "C:\\Temp"),
        ("SystemRoot", "C:\\Windows"),
        ("windir", "C:\\Windows"),
        ("PATHEXT", ".COM;.EXE"),
        ("LANG", "en-US"),
        ("NODE_OPTIONS", "--trace-warnings"),
    ]);
    let env = build_child_env(
        &parent,
        ServerPlatform::Windows,
        &secrets("cipher-key-value"),
    )
    .expect("child env");
    assert_eq!(
        env.get("SystemRoot").map(|v| v.as_str()),
        Some("C:\\Windows")
    );
    assert_eq!(env.get("PATHEXT").map(|v| v.as_str()), Some(".COM;.EXE"));
    assert!(!env.contains_key("NODE_OPTIONS"));
    let mut with_llm = secrets("cipher-key-value");
    with_llm.llm_key = Some(LlmKeySecret {
        env_name: None,
        value: Some("sk-llm-key".to_string()),
    });
    let env = build_child_env(
        &env_map(&[("PATH", "/usr/bin")]),
        ServerPlatform::Linux,
        &with_llm,
    )
    .expect("child env");
    assert_eq!(
        env.get(DEFAULT_LLM_KEY_ENV).map(|v| v.as_str()),
        Some("sk-llm-key")
    );
    let mut custom = secrets("cipher-key-value");
    custom.llm_key = Some(LlmKeySecret {
        env_name: Some("SMOKE_LLM_KEY".to_string()),
        value: Some("sk-custom".to_string()),
    });
    let env = build_child_env(&env_map(&[]), ServerPlatform::Linux, &custom).expect("child env");
    assert_eq!(
        env.get("SMOKE_LLM_KEY").map(|v| v.as_str()),
        Some("sk-custom")
    );
    assert!(!env.contains_key(DEFAULT_LLM_KEY_ENV));
    let mut empty = secrets("cipher-key-value");
    empty.llm_key = Some(LlmKeySecret {
        env_name: Some("CUSTOM_KEY".to_string()),
        value: Some(String::new()),
    });
    let env = build_child_env(&env_map(&[]), ServerPlatform::Linux, &empty).expect("child env");
    assert!(!env.contains_key("CUSTOM_KEY"));
}

#[test]
fn child_env_rejects_bad_cipher_and_llm_names() {
    let err = build_child_env(&env_map(&[]), ServerPlatform::Linux, &secrets(""))
        .expect_err("cipher required");
    assert_eq!(err, ChildEnvError::MissingCipherKey);
    assert_eq!(
        err.to_string(),
        "cipher key is required for the child environment"
    );
    let mut bad = secrets("cipher");
    bad.llm_key = Some(LlmKeySecret {
        env_name: Some("bad name".to_string()),
        value: Some("value".to_string()),
    });
    assert_eq!(
        build_child_env(&env_map(&[]), ServerPlatform::Linux, &bad).expect_err("invalid name"),
        ChildEnvError::InvalidLlmKeyEnvName
    );
    let mut conflict = secrets("cipher");
    conflict.llm_key = Some(LlmKeySecret {
        env_name: Some("PATH".to_string()),
        value: Some("value".to_string()),
    });
    assert_eq!(
        build_child_env(&env_map(&[]), ServerPlatform::Linux, &conflict).expect_err("conflict"),
        ChildEnvError::ConflictingLlmKeyEnvName
    );
    let mut cipher_conflict = secrets("cipher");
    cipher_conflict.llm_key = Some(LlmKeySecret {
        env_name: Some(CIPHER_KEY_ENV.to_string()),
        value: Some("value".to_string()),
    });
    assert_eq!(
        build_child_env(&env_map(&[]), ServerPlatform::Linux, &cipher_conflict)
            .expect_err("cipher conflict"),
        ChildEnvError::ConflictingLlmKeyEnvName
    );
}

#[test]
fn toml_string_escaping() {
    assert_eq!(toml_string("abc"), "\"abc\"");
    assert_eq!(toml_string("a\"b"), "\"a\\\"b\"");
    assert_eq!(toml_string("a\\b"), "\"a\\\\b\"");
    assert_eq!(toml_string("a\nb"), "\"a\\nb\"");
    assert_eq!(toml_string("a\tb"), "\"a\\tb\"");
    assert_eq!(toml_string("a\rb"), "\"a\\rb\"");
    assert_eq!(toml_string("a\u{0001}b"), "\"a\\u0001b\"");
    assert_eq!(toml_string("a\u{007f}b"), "\"a\\u007fb\"");
    assert_eq!(
        toml_string("C:\\Users\\user\\POP Harness\\server"),
        "\"C:\\\\Users\\\\user\\\\POP Harness\\\\server\""
    );
    let value = "quote \" backslash \\ newline \n tab \t";
    let parsed: String = serde_json::from_str(&toml_string(value)).expect("json parse");
    assert_eq!(parsed, value);
}

fn toml_input() -> PophTomlInput {
    PophTomlInput {
        address: None,
        port: 7480,
        data_directory:
            "/home/user/.local/share/io.github.vallewillian-source.popharness/server/data"
                .to_string(),
        default_locale: "en-GB".to_string(),
        llm: Some(LlmProviderInput {
            url_base: "https://api.example.com/v1".to_string(),
            model: "model-a".to_string(),
            key_env: None,
        }),
        global_token_hash: Some("$argon2id$hash-value".to_string()),
        global_token_label: None,
    }
}

#[test]
fn poph_toml_golden_with_llm_and_token() {
    assert_eq!(
        render_poph_toml(&toml_input()),
        fixture("poph-with-llm.toml")
    );
}

#[test]
fn poph_toml_golden_minimal_and_options() {
    let minimal = PophTomlInput {
        port: 7481,
        data_directory: "/srv/data".to_string(),
        default_locale: "en-US".to_string(),
        llm: None,
        global_token_hash: None,
        ..toml_input()
    };
    let rendered = render_poph_toml(&minimal);
    assert_eq!(rendered, fixture("poph-minimal.toml"));
    assert!(!rendered.contains("[llm]"));
    assert!(!rendered.contains("[admin]"));
    let mut custom = toml_input();
    custom.llm = Some(LlmProviderInput {
        url_base: "http://127.0.0.1:9/v1".to_string(),
        model: "smoke-model".to_string(),
        key_env: Some("SMOKE_LLM_KEY".to_string()),
    });
    assert!(render_poph_toml(&custom).contains("key_env = \"SMOKE_LLM_KEY\""));
    let mut quoted = toml_input();
    quoted.data_directory = "C:\\data\\\"quoted\"".to_string();
    quoted.llm = None;
    quoted.global_token_hash = None;
    assert!(render_poph_toml(&quoted).contains("directory = \"C:\\\\data\\\\\\\"quoted\\\"\""));
    let mut labelled = toml_input();
    labelled.port = 7499;
    labelled.global_token_label = Some("owner".to_string());
    let labelled_text = render_poph_toml(&labelled);
    assert!(labelled_text.contains("port = 7499"));
    assert!(labelled_text.contains("label = \"owner\""));
    assert_eq!(DEFAULT_GLOBAL_TOKEN_LABEL, "desktop");
}

#[test]
fn poph_toml_write_is_atomic_with_0600() {
    let dir = temp_dir("config");
    let path = dir.join("server").join("poph.toml");
    write_poph_toml(&path, &toml_input()).expect("write toml");
    assert_eq!(
        fs::read_to_string(&path).expect("read toml"),
        fixture("poph-with-llm.toml")
    );
    #[cfg(unix)]
    assert_eq!(file_mode(&path), 0o600);
    let entries = fs::read_dir(path.parent().expect("parent")).expect("read dir");
    for entry in entries {
        let name = entry.expect("entry").file_name();
        let text = name.to_string_lossy();
        assert!(!text.contains(".tmp-"), "leftover temp file {text}");
    }
}

#[test]
fn types_defaults_and_step_order() {
    let empty = empty_local_server_state();
    assert_eq!(empty.status, LocalServerStatus::Stopped);
    assert_eq!(empty.port, None);
    assert_eq!(empty.version, None);
    assert_eq!(empty.last_error, None);
    assert_eq!(empty.updated_at, None);
    assert!(empty.completed_steps.is_empty());
    let mut fresh = empty_local_server_state();
    fresh.completed_steps.push(ProvisionStepId::Check);
    assert!(empty_local_server_state().completed_steps.is_empty());
    assert_eq!(
        PROVISION_STEP_IDS.map(|step| step.as_str()),
        [
            "check",
            "config",
            "migrate",
            "model",
            "token",
            "organization"
        ]
    );
    assert_eq!(DEFAULT_LLM_KEY_ENV, "POPH_DESKTOP_LLM_KEY");
    let round_trip: LocalServerState =
        serde_json::from_str(&serde_json::to_string(&empty).expect("encode")).expect("decode");
    assert_eq!(round_trip, empty);
    let text = serde_json::to_string(&empty).expect("encode");
    assert!(text.contains("\"lastError\":null"));
    assert!(text.contains("\"updatedAt\":null"));
    assert!(text.contains("\"completedSteps\":[]"));
}

#[test]
fn state_round_trip_validation_and_mode() {
    let dir = temp_dir("state");
    let path = dir.join("server").join("state.json");
    assert_eq!(read_local_server_state(&path), empty_local_server_state());
    fs::create_dir_all(path.parent().expect("parent")).expect("seed dir");
    fs::write(&path, "not json").expect("seed corrupt");
    assert!(read_local_server_state(&path).completed_steps.is_empty());
    assert_eq!(
        read_local_server_state(&path).status,
        LocalServerStatus::Stopped
    );
    let mut state = empty_local_server_state();
    state.status = LocalServerStatus::Failed;
    state.port = Some(7482);
    state.version = Some("0.1.0".to_string());
    state.last_error = Some("boom".to_string());
    state.updated_at = Some("2026-12-20T00:00:00.000Z".to_string());
    state.completed_steps = vec![
        ProvisionStepId::Token,
        ProvisionStepId::Check,
        ProvisionStepId::Token,
    ];
    write_local_server_state(&path, &state).expect("write state");
    #[cfg(unix)]
    assert_eq!(file_mode(&path), 0o600);
    let read = read_local_server_state(&path);
    assert_eq!(read.status, LocalServerStatus::Failed);
    assert_eq!(read.port, Some(7482));
    assert_eq!(read.version.as_deref(), Some("0.1.0"));
    assert_eq!(read.last_error.as_deref(), Some("boom"));
    assert_eq!(read.updated_at.as_deref(), Some("2026-12-20T00:00:00.000Z"));
    assert_eq!(
        read.completed_steps,
        vec![ProvisionStepId::Check, ProvisionStepId::Token]
    );
    let text = fs::read_to_string(&path).expect("read state text");
    assert!(text.contains("\"status\": \"failed\""));
    assert!(text.ends_with('\n'));
    fs::write(&path, fixture("state-valid.json")).expect("seed fixture");
    let from_fixture = read_local_server_state(&path);
    assert_eq!(from_fixture.port, Some(7482));
    assert_eq!(
        from_fixture.completed_steps,
        vec![ProvisionStepId::Check, ProvisionStepId::Token]
    );
    let strict = read_state_file_strict(&path).expect("strict read");
    assert_eq!(strict.status, LocalServerStatus::Failed);
    fs::write(&path, "{\"status\":\"bogus\"}").expect("seed bogus");
    assert_eq!(
        read_local_server_state(&path).status,
        LocalServerStatus::Stopped
    );
    assert_eq!(read_state_file_strict(&path), None);
    fs::write(&path, "[1,2]").expect("seed array");
    assert_eq!(read_local_server_state(&path), empty_local_server_state());
}

#[test]
fn binaries_packaged_resolution() {
    let always: &dyn Fn(&str) -> bool = &|_| true;
    let result = resolve_server_binaries(&ResolveBinariesInput {
        platform: ServerPlatform::Linux,
        is_packaged: true,
        resources_path: Some("/opt/pop-harness/resources"),
        env: &no_env,
        dev_binary_dir: None,
        exists: always,
    });
    assert_eq!(
        result,
        BinaryResolution::Ok {
            binaries: poph_desktop_tauri_core::local::binaries::ResolvedBinaries {
                poph: "/opt/pop-harness/resources/server/poph".to_string(),
                extractor: Some("/opt/pop-harness/resources/server/poph-extractor".to_string()),
                source: BinarySource::Packaged,
            },
            missing: Vec::new(),
        }
    );
    let never: &dyn Fn(&str) -> bool = &|_| false;
    let missing = resolve_server_binaries(&ResolveBinariesInput {
        platform: ServerPlatform::Linux,
        is_packaged: true,
        resources_path: Some("/opt/app/resources"),
        env: &no_env,
        dev_binary_dir: None,
        exists: never,
    });
    assert_eq!(missing.code(), Some("missing_binary"));
    assert_eq!(missing.missing().len(), 2);
    let no_resources = resolve_server_binaries(&ResolveBinariesInput {
        platform: ServerPlatform::Linux,
        is_packaged: true,
        resources_path: None,
        env: &no_env,
        dev_binary_dir: None,
        exists: always,
    });
    assert_eq!(no_resources.code(), Some("missing_binary"));
    let win = resolve_server_binaries(&ResolveBinariesInput {
        platform: ServerPlatform::Windows,
        is_packaged: true,
        resources_path: Some("C:\\Program Files\\POP Harness\\resources"),
        env: &no_env,
        dev_binary_dir: None,
        exists: always,
    });
    match win {
        BinaryResolution::Ok { binaries, .. } => {
            assert_eq!(
                binaries.poph,
                "C:\\Program Files\\POP Harness\\resources\\server\\poph.exe"
            );
        }
        other => panic!("expected packaged ok, got {other:?}"),
    }
}

#[test]
fn binaries_dev_overrides() {
    let always: &dyn Fn(&str) -> bool = &|_| true;
    let env = env_map(&[(DEV_BINARY_ENV, "/work/target/release/poph")]);
    let get = |name: &str| env.get(name).cloned();
    let result = resolve_server_binaries(&ResolveBinariesInput {
        platform: ServerPlatform::Linux,
        is_packaged: false,
        resources_path: Some("/ignored"),
        env: &get,
        dev_binary_dir: None,
        exists: always,
    });
    match result {
        BinaryResolution::Ok { binaries, .. } => {
            assert_eq!(binaries.poph, "/work/target/release/poph");
            assert_eq!(
                binaries.extractor.as_deref(),
                Some("/work/target/release/poph-extractor")
            );
            assert_eq!(binaries.source, BinarySource::Dev);
        }
        other => panic!("expected dev ok, got {other:?}"),
    }
    let env_dir = env_map(&[(DEV_BINARY_DIR_ENV, "C:\\work\\target\\release")]);
    let get_dir = |name: &str| env_dir.get(name).cloned();
    let win = resolve_server_binaries(&ResolveBinariesInput {
        platform: ServerPlatform::Windows,
        is_packaged: false,
        resources_path: None,
        env: &get_dir,
        dev_binary_dir: None,
        exists: always,
    });
    match win {
        BinaryResolution::Ok { binaries, .. } => {
            assert_eq!(binaries.poph, "C:\\work\\target\\release\\poph.exe");
        }
        other => panic!("expected win dev ok, got {other:?}"),
    }
    let sibling_missing: &dyn Fn(&str) -> bool = &|path: &str| !path.ends_with("poph-extractor");
    let optional = resolve_server_binaries(&ResolveBinariesInput {
        platform: ServerPlatform::Linux,
        is_packaged: false,
        resources_path: None,
        env: &get,
        dev_binary_dir: None,
        exists: sibling_missing,
    });
    match optional {
        BinaryResolution::Ok { binaries, .. } => {
            assert_eq!(binaries.extractor, None);
        }
        other => panic!("expected optional extractor, got {other:?}"),
    }
    let env_extractor = env_map(&[
        (DEV_BINARY_ENV, "/work/target/release/poph"),
        (DEV_EXTRACTOR_ENV, "/tools/missing-extractor"),
    ]);
    let get_extractor = |name: &str| env_extractor.get(name).cloned();
    let poph_only: &dyn Fn(&str) -> bool = &|path: &str| path.ends_with("/poph");
    let missing_extractor = resolve_server_binaries(&ResolveBinariesInput {
        platform: ServerPlatform::Linux,
        is_packaged: false,
        resources_path: None,
        env: &get_extractor,
        dev_binary_dir: None,
        exists: poph_only,
    });
    assert_eq!(
        missing_extractor.missing(),
        &["/tools/missing-extractor".to_string()]
    );
    let unconfigured = resolve_server_binaries(&ResolveBinariesInput {
        platform: ServerPlatform::Linux,
        is_packaged: false,
        resources_path: None,
        env: &no_env,
        dev_binary_dir: None,
        exists: always,
    });
    match unconfigured {
        BinaryResolution::MissingBinary { message, .. } => {
            assert_eq!(
                message,
                format!(
                    "server binary is not configured: set {DEV_BINARY_ENV} or {DEV_BINARY_DIR_ENV}"
                )
            );
        }
        other => panic!("expected unconfigured, got {other:?}"),
    }
    let input_dir = resolve_server_binaries(&ResolveBinariesInput {
        platform: ServerPlatform::Linux,
        is_packaged: false,
        resources_path: None,
        env: &no_env,
        dev_binary_dir: Some("/work/target/release"),
        exists: always,
    });
    match input_dir {
        BinaryResolution::Ok { binaries, .. } => {
            assert_eq!(binaries.poph, "/work/target/release/poph");
        }
        other => panic!("expected input dir ok, got {other:?}"),
    }
    let unused: LocalServerEnv = BTreeMap::new();
    assert!(unused.is_empty());
}
