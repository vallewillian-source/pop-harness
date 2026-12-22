use poph_desktop_tauri_core::local::llm_test::{
    LLM_TEST_TIMEOUT_MS, LlmConnectionErrorCode, LlmConnectionOptions, LlmConnectionResult,
    LlmHttpClient, test_llm_connection,
};
use poph_desktop_tauri_core::local::paths::{ServerPaths, ServerPlatform, build_server_paths};
use poph_desktop_tauri_core::local::port::PortProbe;
use poph_desktop_tauri_core::local::provisioner::{
    CancelToken, ProvisionLlm, ProvisionOptions, ProvisionOrganization, ProvisionProgress,
    ProvisionProgressStatus, apply_token_hash, derive_organization_slug,
    is_valid_organization_slug, parse_config_facts, provision_local_server, run_provision_step,
};
use poph_desktop_tauri_core::local::secrets::{
    MemoryKeyring, SecretsBackend, SecretsOptions, load_secrets,
};
use poph_desktop_tauri_core::local::state::{read_local_server_state, write_local_server_state};
use poph_desktop_tauri_core::local::types::{
    LocalServerEnv, LocalServerState, LocalServerStatus, PROVISION_STEP_IDS, ProvisionStepId,
};
use poph_desktop_tauri_core::probe::{HttpError, HttpErrorKind, HttpResponse};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const API_KEY: &str = "sk-llm-secret-value-123456";
const NEW_API_KEY: &str = "sk-llm-new-secret-987654";

fn fake_poph() -> String {
    env!("CARGO_BIN_EXE_fake-poph").to_string()
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_root(label: &str) -> PathBuf {
    let serial = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!(
        "poph-tauri-prov-{}-{}-{}",
        label,
        std::process::id(),
        serial
    ));
    fs::create_dir_all(&path).expect("temp root");
    path
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
}

struct AlwaysFree;

impl PortProbe for AlwaysFree {
    fn is_port_free(&self, _port: u16) -> bool {
        true
    }
}

struct AlwaysBusy;

impl PortProbe for AlwaysBusy {
    fn is_port_free(&self, _port: u16) -> bool {
        false
    }
}

#[derive(Debug, Deserialize)]
struct FakeCall {
    command: Option<String>,
    args: Vec<String>,
    cwd: String,
}

struct Harness {
    root: PathBuf,
    paths: ServerPaths,
    options: ProvisionOptions,
    control_path: PathBuf,
    calls_path: PathBuf,
    fake_state_path: PathBuf,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl Harness {
    fn set_control(&self, value: Value) {
        fs::create_dir_all(&self.paths.server_dir).expect("server dir");
        fs::write(
            &self.control_path,
            format!("{}\n", serde_json::to_string(&value).expect("json")),
        )
        .expect("control");
    }

    fn calls(&self) -> Vec<FakeCall> {
        let Ok(text) = fs::read_to_string(&self.calls_path) else {
            return Vec::new();
        };
        text.lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str::<FakeCall>(line).expect("call json"))
            .collect()
    }

    fn fake_state(&self) -> Value {
        fs::read_to_string(&self.fake_state_path)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .unwrap_or_else(|| json!({"orgs": [], "departments": []}))
    }

    fn set_fake_state(&self, value: &Value) {
        fs::write(
            &self.fake_state_path,
            format!("{}\n", serde_json::to_string(value).expect("json")),
        )
        .expect("fake state");
    }
}

fn parent_env(root: &Path) -> LocalServerEnv {
    let home = root.join("home");
    let temporary = root.join("tmp");
    fs::create_dir_all(&home).expect("home");
    fs::create_dir_all(&temporary).expect("tmp");
    let mut env: LocalServerEnv = BTreeMap::new();
    env.insert(
        "PATH".to_string(),
        std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string()),
    );
    env.insert("HOME".to_string(), home.to_string_lossy().into_owned());
    env.insert(
        "TMPDIR".to_string(),
        temporary.to_string_lossy().into_owned(),
    );
    env.insert("LANG".to_string(), "C.UTF-8".to_string());
    env
}

fn create_harness(label: &str, modify: impl FnOnce(&mut ProvisionOptions)) -> Harness {
    let root = temp_root(label);
    let paths = build_server_paths(
        &root.join("server").to_string_lossy(),
        ServerPlatform::Linux,
    );
    fs::create_dir_all(&paths.server_dir).expect("server dir");
    let env = parent_env(&root);
    let secrets = SecretsOptions::with_keyring(Arc::new(MemoryKeyring::new()));
    let mut options = ProvisionOptions::new(paths.clone(), fake_poph())
        .with_platform(ServerPlatform::Linux)
        .with_parent_env(env)
        .with_secrets(secrets)
        .with_port_probe(Arc::new(AlwaysFree))
        .with_organization(ProvisionOrganization {
            name: "Acme Support".to_string(),
            slug: Some("acme-support".to_string()),
            department_name: None,
        })
        .with_llm(
            ProvisionLlm::new("https://llm.example.test/v1", "model-a").with_api_key(API_KEY),
        );
    modify(&mut options);
    let control_path = PathBuf::from(&paths.server_dir).join(".fake-poph-control.json");
    let calls_path = PathBuf::from(&paths.server_dir).join(".fake-poph-calls.jsonl");
    let fake_state_path = PathBuf::from(&paths.server_dir).join(".fake-poph-state.json");
    Harness {
        root,
        paths,
        options,
        control_path,
        calls_path,
        fake_state_path,
    }
}

fn command_names(calls: &[FakeCall]) -> Vec<Option<String>> {
    calls.iter().map(|call| call.command.clone()).collect()
}

fn secret_values(options: &ProvisionOptions) -> Vec<String> {
    match load_secrets(Path::new(&options.paths.secrets_path), &options.secrets) {
        Ok(loaded) => {
            let mut values = vec![
                loaded.record.cipher_key.clone(),
                loaded.record.admin_token.unwrap_or_default(),
                loaded.record.llm_key.unwrap_or_default(),
                API_KEY.to_string(),
                NEW_API_KEY.to_string(),
            ];
            values.retain(|value| !value.is_empty());
            values
        }
        Err(_) => vec![API_KEY.to_string(), NEW_API_KEY.to_string()],
    }
}

fn assert_no_secrets(text: &str, values: &[String]) {
    for value in values {
        assert!(!text.contains(value), "leaked secret in {text}");
    }
}

#[cfg(unix)]
fn mode_of(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).expect("metadata").permissions().mode() & 0o777
}

#[test]
fn provision_runs_every_step_in_order_and_reports_no_secrets() {
    let harness = create_harness("happy", |_| {});
    let events: Arc<Mutex<Vec<ProvisionProgress>>> = Arc::new(Mutex::new(Vec::new()));
    let captured = events.clone();
    let mut options = harness.options.clone();
    options.on_progress = Some(Arc::new(move |event| {
        captured.lock().expect("events").push(event.clone());
    }));
    let runtime = runtime();
    let result = runtime.block_on(provision_local_server(&options));
    assert!(result.ok);
    assert!(!result.cancelled);
    assert!(result.error.is_none());
    assert!(result.failed_step.is_none());
    assert_eq!(result.state.completed_steps, PROVISION_STEP_IDS.to_vec());
    assert_eq!(result.state.port, Some(7480));
    assert_eq!(result.state.version.as_deref(), Some("0.3.0"));
    assert_eq!(result.state.status, LocalServerStatus::Stopped);
    assert!(result.state.last_error.is_none());
    assert!(result.state.updated_at.is_some());
    assert_eq!(result.secrets_backend, Some(SecretsBackend::SecretService));
    assert!(!result.fallback_notice);
    let step_ids: Vec<ProvisionStepId> = result.steps.iter().map(|step| step.step).collect();
    assert_eq!(step_ids, PROVISION_STEP_IDS.to_vec());
    assert!(result.steps.iter().all(|step| step.ok));
    let loaded = load_secrets(Path::new(&harness.paths.secrets_path), &options.secrets)
        .expect("secrets load");
    let record = loaded.record;
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    assert_eq!(STANDARD.decode(&record.cipher_key).expect("b64").len(), 32);
    assert_eq!(record.llm_key.as_deref(), Some(API_KEY));
    assert!(
        record
            .admin_token
            .as_deref()
            .is_some_and(|token| token.starts_with("poph_gt_"))
    );
    let secrets = secret_values(&options);
    assert!(secrets.len() >= 3);
    #[cfg(unix)]
    assert_eq!(mode_of(Path::new(&harness.paths.secrets_path)), 0o600);
    #[cfg(unix)]
    assert_eq!(mode_of(Path::new(&harness.paths.config_path)), 0o600);
    #[cfg(unix)]
    assert_eq!(mode_of(Path::new(&harness.paths.state_path)), 0o600);
    let config_text = fs::read_to_string(&harness.paths.config_path).expect("config");
    for expected in [
        "[server]",
        "address = \"127.0.0.1\"",
        "port = 7480",
        "[llm]",
        "provider = \"openai_compativel\"",
        "url_base = \"https://llm.example.test/v1\"",
        "key_env = \"POPH_DESKTOP_LLM_KEY\"",
        "model = \"model-a\"",
        "[auth]",
        "mode = \"token\"",
        "[admin]",
        "label = \"desktop\"",
        "hash = \"$argon2id$",
    ] {
        assert!(config_text.contains(expected), "missing {expected}");
    }
    assert_no_secrets(&config_text, &secrets);
    let state_text = fs::read_to_string(&harness.paths.state_path).expect("state");
    assert_no_secrets(&state_text, &secrets);
    let secrets_text = fs::read_to_string(&harness.paths.secrets_path).expect("secrets");
    assert_no_secrets(&secrets_text, &secrets);
    let facts = parse_config_facts(&config_text);
    assert_eq!(facts.port, Some(7480));
    assert!(
        facts
            .token_hash
            .as_deref()
            .is_some_and(|hash| hash.starts_with("$argon2id$"))
    );
    assert_eq!(facts.token_label.as_deref(), Some("desktop"));
    for step in &result.steps {
        assert_no_secrets(&step.output, &secrets);
    }
    let events = events.lock().expect("events").clone();
    for event in &events {
        assert_no_secrets(&event.output, &secrets);
    }
    let token_step = result
        .steps
        .iter()
        .find(|step| step.step == ProvisionStepId::Token)
        .expect("token step");
    assert!(token_step.output.contains("[hidden]"));
    assert!(
        !token_step
            .output
            .contains(record.admin_token.as_deref().unwrap_or("missing"))
    );
    let calls = harness.calls();
    assert_eq!(
        command_names(&calls),
        vec![
            Some("version".to_string()),
            Some("migrate".to_string()),
            Some("model".to_string()),
            Some("token".to_string()),
            Some("org-show".to_string()),
            Some("org-create".to_string()),
            Some("department-list".to_string()),
            Some("department-create".to_string()),
        ]
    );
    for call in &calls {
        let index = call
            .args
            .iter()
            .position(|arg| arg == "--config")
            .expect("config arg");
        assert_eq!(call.args[index + 1], harness.paths.config_path);
        assert!(!call.cwd.is_empty());
        if call.command.as_deref() == Some("version") {
            assert!(call.args.contains(&"--version".to_string()));
        } else {
            assert!(call.args.contains(&"--json".to_string()));
        }
    }
    let model_call = calls
        .iter()
        .find(|call| call.command.as_deref() == Some("model"))
        .expect("model call");
    assert_eq!(
        model_call.args,
        vec![
            "--config".to_string(),
            harness.paths.config_path.clone(),
            "model".to_string(),
            "install".to_string(),
            "--json".to_string(),
        ]
    );
    let org_call = calls
        .iter()
        .find(|call| call.command.as_deref() == Some("org-create"))
        .expect("org call");
    assert!(org_call.args.contains(&"--offline".to_string()));
    assert!(org_call.args.contains(&"--slug".to_string()));
    assert!(org_call.args.contains(&"acme-support".to_string()));
    let department_call = calls
        .iter()
        .find(|call| call.command.as_deref() == Some("department-create"))
        .expect("department call");
    assert!(department_call.args.contains(&"--offline".to_string()));
    assert!(department_call.args.contains(&"--org".to_string()));
    assert!(department_call.args.contains(&"Support".to_string()));
    let fake_state = harness.fake_state();
    let slugs: Vec<&str> = fake_state["orgs"]
        .as_array()
        .expect("orgs")
        .iter()
        .filter_map(|org| org["slug"].as_str())
        .collect();
    assert_eq!(slugs, vec!["acme-support"]);
    let departments: Vec<&str> = fake_state["departments"]
        .as_array()
        .expect("departments")
        .iter()
        .filter_map(|item| item["name"].as_str())
        .collect();
    assert_eq!(departments, vec!["Support"]);
    assert!(
        events
            .iter()
            .any(|event| event.status == ProvisionProgressStatus::Completed)
    );
}

fn earlier_commands(step: ProvisionStepId) -> Vec<&'static str> {
    match step {
        ProvisionStepId::Check => vec!["version", "doctor"],
        ProvisionStepId::Config => vec![],
        ProvisionStepId::Migrate => vec!["migrate"],
        ProvisionStepId::Model => vec!["model"],
        ProvisionStepId::Token => vec!["token"],
        ProvisionStepId::Organization => vec![
            "org-show",
            "org-create",
            "department-list",
            "department-create",
        ],
    }
}

#[test]
fn resume_after_failure_at_each_step() {
    for failed_step in PROVISION_STEP_IDS {
        let harness = create_harness("resume", |_| {});
        let failed_index = PROVISION_STEP_IDS
            .iter()
            .position(|step| *step == failed_step)
            .expect("index");
        let expected_completed = PROVISION_STEP_IDS[..failed_index].to_vec();
        let mut config_blocked = false;
        match failed_step {
            ProvisionStepId::Check => harness.set_control(json!({"fail": ["version"]})),
            ProvisionStepId::Config => {
                fs::create_dir_all(&harness.paths.config_path).expect("block config");
                config_blocked = true;
            }
            ProvisionStepId::Migrate => harness.set_control(json!({"fail": ["migrate"]})),
            ProvisionStepId::Model => harness.set_control(json!({"fail": ["model"]})),
            ProvisionStepId::Token => harness.set_control(json!({"fail": ["token"]})),
            ProvisionStepId::Organization => harness.set_control(json!({"fail": ["org-create"]})),
        }
        let runtime = runtime();
        let first = runtime.block_on(provision_local_server(&harness.options));
        assert!(!first.ok, "step {failed_step:?}");
        assert!(!first.cancelled);
        assert_eq!(first.failed_step, Some(failed_step));
        assert_eq!(
            first.error.as_ref().map(|error| error.step),
            Some(failed_step)
        );
        assert_eq!(first.state.completed_steps, expected_completed);
        assert_eq!(first.steps.len(), failed_index + 1);
        assert!(first.state.last_error.is_some());
        let stored = read_local_server_state(Path::new(&harness.paths.state_path));
        assert_eq!(stored.completed_steps, expected_completed);
        assert_eq!(stored.last_error, first.state.last_error);
        let secret_check = secret_values(&harness.options);
        assert!(
            !first
                .error
                .as_ref()
                .map(|error| error.message.contains(API_KEY))
                .unwrap_or(false)
        );
        let state_text = fs::read_to_string(&harness.paths.state_path).expect("state");
        assert_no_secrets(&state_text, &secret_check);
        let cipher_before = load_secrets(
            Path::new(&harness.paths.secrets_path),
            &harness.options.secrets,
        )
        .ok()
        .map(|loaded| loaded.record.cipher_key);
        let calls_before = harness.calls();
        let count_of = |calls: &[FakeCall], name: &str| {
            calls
                .iter()
                .filter(|call| call.command.as_deref() == Some(name))
                .count()
        };
        if config_blocked {
            fs::remove_dir_all(&harness.paths.config_path).expect("unblock config");
        } else {
            harness.set_control(json!({"fail": []}));
        }
        let second = runtime.block_on(provision_local_server(&harness.options));
        assert!(second.ok, "resume {failed_step:?}: {:?}", second.error);
        assert!(second.error.is_none());
        assert_eq!(second.state.completed_steps, PROVISION_STEP_IDS.to_vec());
        assert!(second.state.last_error.is_none());
        let calls_after = harness.calls();
        let resumed = &calls_after[calls_before.len()..];
        let mut earlier: Vec<&str> = Vec::new();
        for step in PROVISION_STEP_IDS[..failed_index].iter() {
            earlier.extend(earlier_commands(*step));
        }
        for name in earlier {
            assert_eq!(
                count_of(resumed, name),
                0,
                "earlier command {name} repeated after failure at {failed_step:?}"
            );
        }
        if failed_step == ProvisionStepId::Token {
            assert_eq!(
                count_of(&calls_after, "token"),
                count_of(&calls_before, "token") + 1
            );
        }
        if failed_step == ProvisionStepId::Organization {
            assert_eq!(
                count_of(&calls_after, "token"),
                count_of(&calls_before, "token")
            );
            assert_eq!(
                count_of(&calls_after, "org-create"),
                count_of(&calls_before, "org-create") + 1
            );
        }
        let loaded_after = load_secrets(
            Path::new(&harness.paths.secrets_path),
            &harness.options.secrets,
        )
        .expect("load after");
        if let Some(cipher) = cipher_before {
            assert_eq!(loaded_after.record.cipher_key, cipher);
        }
    }
}

#[test]
fn skips_token_step_when_hash_already_exists() {
    let harness = create_harness("token-skip", |_| {});
    let runtime = runtime();
    let first = runtime.block_on(provision_local_server(&harness.options));
    assert!(first.ok);
    let loaded_before = load_secrets(
        Path::new(&harness.paths.secrets_path),
        &harness.options.secrets,
    )
    .expect("load before");
    let config_before = fs::read_to_string(&harness.paths.config_path).expect("config");
    let token_calls_before = harness
        .calls()
        .iter()
        .filter(|call| call.command.as_deref() == Some("token"))
        .count();
    let outcome = runtime.block_on(run_provision_step(ProvisionStepId::Token, &harness.options));
    assert!(outcome.ok);
    assert!(outcome.skipped);
    let token_calls_after = harness
        .calls()
        .iter()
        .filter(|call| call.command.as_deref() == Some("token"))
        .count();
    assert_eq!(token_calls_after, token_calls_before);
    let loaded_after = load_secrets(
        Path::new(&harness.paths.secrets_path),
        &harness.options.secrets,
    )
    .expect("load after");
    assert_eq!(
        loaded_after.record.admin_token,
        loaded_before.record.admin_token
    );
    assert_eq!(
        loaded_after.record.cipher_key,
        loaded_before.record.cipher_key
    );
    assert_eq!(
        fs::read_to_string(&harness.paths.config_path).expect("config"),
        config_before
    );
}

#[test]
fn recovers_after_a_crash_that_lost_state_json() {
    let harness = create_harness("lost-state", |_| {});
    let runtime = runtime();
    let first = runtime.block_on(provision_local_server(&harness.options));
    assert!(first.ok);
    let loaded_before = load_secrets(
        Path::new(&harness.paths.secrets_path),
        &harness.options.secrets,
    )
    .expect("load before");
    fs::remove_file(&harness.paths.state_path).expect("remove state");
    let second = runtime.block_on(provision_local_server(&harness.options));
    assert!(second.ok);
    assert_eq!(second.state.completed_steps, PROVISION_STEP_IDS.to_vec());
    let names = command_names(&harness.calls());
    assert_eq!(
        names
            .iter()
            .filter(|name| name.as_deref() == Some("token"))
            .count(),
        1
    );
    assert_eq!(
        names
            .iter()
            .filter(|name| name.as_deref() == Some("org-create"))
            .count(),
        1
    );
    assert_eq!(
        names
            .iter()
            .filter(|name| name.as_deref() == Some("department-create"))
            .count(),
        1
    );
    let loaded_after = load_secrets(
        Path::new(&harness.paths.secrets_path),
        &harness.options.secrets,
    )
    .expect("load after");
    assert_eq!(
        loaded_after.record.cipher_key,
        loaded_before.record.cipher_key
    );
    assert_eq!(
        loaded_after.record.admin_token,
        loaded_before.record.admin_token
    );
}

#[test]
fn skips_org_creation_when_slug_exists_and_creates_missing_department() {
    let harness = create_harness("org-department", |_| {});
    let runtime = runtime();
    let first = runtime.block_on(provision_local_server(&harness.options));
    assert!(first.ok);
    let state = harness.fake_state();
    harness.set_fake_state(&json!({"orgs": state["orgs"], "departments": []}));
    let org_calls_before = harness
        .calls()
        .iter()
        .filter(|call| call.command.as_deref() == Some("org-create"))
        .count();
    let second = runtime.block_on(run_provision_step(
        ProvisionStepId::Organization,
        &harness.options,
    ));
    assert!(second.ok);
    assert!(!second.skipped);
    let org_calls_after = harness
        .calls()
        .iter()
        .filter(|call| call.command.as_deref() == Some("org-create"))
        .count();
    assert_eq!(org_calls_after, org_calls_before);
    let departments: Vec<String> = harness.fake_state()["departments"]
        .as_array()
        .expect("departments")
        .iter()
        .filter_map(|item| item["name"].as_str().map(str::to_string))
        .collect();
    assert_eq!(departments, vec!["Support".to_string()]);
    let dept_calls_before = harness
        .calls()
        .iter()
        .filter(|call| call.command.as_deref() == Some("department-create"))
        .count();
    let third = runtime.block_on(run_provision_step(
        ProvisionStepId::Organization,
        &harness.options,
    ));
    assert!(third.ok);
    assert!(third.skipped);
    let dept_calls_after = harness
        .calls()
        .iter()
        .filter(|call| call.command.as_deref() == Some("department-create"))
        .count();
    assert_eq!(dept_calls_after, dept_calls_before);
}

#[test]
fn skips_model_step_by_choice() {
    let harness = create_harness("skip-model", |options| options.skip_model = true);
    let runtime = runtime();
    let result = runtime.block_on(provision_local_server(&harness.options));
    assert!(result.ok);
    assert_eq!(result.state.completed_steps, PROVISION_STEP_IDS.to_vec());
    assert!(!command_names(&harness.calls()).contains(&Some("model".to_string())));
    let model_step = result
        .steps
        .iter()
        .find(|step| step.step == ProvisionStepId::Model)
        .expect("model step");
    assert!(model_step.skipped);
    assert!(model_step.output.contains("skipped"));
}

#[test]
fn uses_file_fallback_when_secrets_backend_is_unavailable() {
    let harness = create_harness("fallback", |options| {
        options.secrets = SecretsOptions::file_only();
    });
    let runtime = runtime();
    let result = runtime.block_on(provision_local_server(&harness.options));
    assert!(result.ok);
    assert_eq!(result.secrets_backend, Some(SecretsBackend::File0600));
    assert!(result.fallback_notice);
    #[cfg(unix)]
    assert_eq!(mode_of(Path::new(&harness.paths.secrets_path)), 0o600);
    let loaded = load_secrets(
        Path::new(&harness.paths.secrets_path),
        &harness.options.secrets,
    )
    .expect("load");
    assert_eq!(loaded.backend, SecretsBackend::File0600);
    assert!(loaded.fallback_notice);
    let secrets = secret_values(&harness.options);
    assert_no_secrets(
        &fs::read_to_string(&harness.paths.secrets_path).expect("secrets"),
        &secrets,
    );
    assert_no_secrets(
        &fs::read_to_string(&harness.paths.config_path).expect("config"),
        &secrets,
    );
    assert_no_secrets(
        &fs::read_to_string(&harness.paths.state_path).expect("state"),
        &secrets,
    );
}

#[test]
fn redacts_secrets_from_failed_command_output_and_state() {
    let harness = create_harness("redact", |_| {});
    harness.set_control(json!({
        "fail": ["migrate"],
        "leakVars": ["POPH_CIPHER_KEY", "POPH_DESKTOP_LLM_KEY"],
    }));
    let runtime = runtime();
    let result = runtime.block_on(provision_local_server(&harness.options));
    assert!(!result.ok);
    assert_eq!(result.failed_step, Some(ProvisionStepId::Migrate));
    let loaded = load_secrets(
        Path::new(&harness.paths.secrets_path),
        &harness.options.secrets,
    )
    .expect("load");
    let secrets = vec![
        loaded.record.cipher_key.clone(),
        loaded
            .record
            .llm_key
            .clone()
            .unwrap_or_else(|| API_KEY.to_string()),
        API_KEY.to_string(),
    ];
    let message = result
        .error
        .as_ref()
        .map(|error| error.message.clone())
        .unwrap_or_default();
    assert!(message.contains("[hidden]"));
    assert_no_secrets(&message, &secrets);
    for step in &result.steps {
        assert_no_secrets(&step.output, &secrets);
    }
    let state_text = fs::read_to_string(&harness.paths.state_path).expect("state");
    assert_no_secrets(&state_text, &secrets);
    assert!(state_text.contains("[hidden]"));
    harness.set_control(json!({"fail": []}));
    let resumed = runtime.block_on(provision_local_server(&harness.options));
    assert!(resumed.ok);
}

#[test]
fn updates_provider_configuration_without_rotating_secrets_or_token() {
    let harness = create_harness("update-config", |_| {});
    let runtime = runtime();
    let first = runtime.block_on(provision_local_server(&harness.options));
    assert!(first.ok);
    let loaded_before = load_secrets(
        Path::new(&harness.paths.secrets_path),
        &harness.options.secrets,
    )
    .expect("load before");
    let facts_before =
        parse_config_facts(&fs::read_to_string(&harness.paths.config_path).expect("config"));
    let token_calls_before = harness
        .calls()
        .iter()
        .filter(|call| call.command.as_deref() == Some("token"))
        .count();
    let mut updated = harness.options.clone();
    updated.llm =
        Some(ProvisionLlm::new("https://new.example.test/v1", "model-b").with_api_key(NEW_API_KEY));
    let outcome = runtime.block_on(run_provision_step(ProvisionStepId::Config, &updated));
    assert!(outcome.ok);
    let config_text = fs::read_to_string(&harness.paths.config_path).expect("config");
    assert!(config_text.contains("url_base = \"https://new.example.test/v1\""));
    assert!(config_text.contains("model = \"model-b\""));
    assert!(config_text.contains("key_env = \"POPH_DESKTOP_LLM_KEY\""));
    assert_eq!(
        parse_config_facts(&config_text).token_hash,
        facts_before.token_hash
    );
    let loaded_after =
        load_secrets(Path::new(&harness.paths.secrets_path), &updated.secrets).expect("load after");
    assert_eq!(
        loaded_after.record.cipher_key,
        loaded_before.record.cipher_key
    );
    assert_eq!(
        loaded_after.record.admin_token,
        loaded_before.record.admin_token
    );
    assert_eq!(loaded_after.record.llm_key.as_deref(), Some(NEW_API_KEY));
    let mut forbidden = vec![
        API_KEY.to_string(),
        NEW_API_KEY.to_string(),
        loaded_before.record.cipher_key.clone(),
        loaded_before.record.admin_token.clone().unwrap_or_default(),
    ];
    forbidden.retain(|value| !value.is_empty());
    assert_no_secrets(&config_text, &forbidden);
    let token_check = runtime.block_on(run_provision_step(ProvisionStepId::Token, &updated));
    assert!(token_check.ok);
    assert!(token_check.skipped);
    let token_calls_after = harness
        .calls()
        .iter()
        .filter(|call| call.command.as_deref() == Some("token"))
        .count();
    assert_eq!(token_calls_after, token_calls_before);
}

#[test]
fn recreates_missing_config_and_token_hash_while_keeping_cipher_key() {
    let harness = create_harness("recreate", |_| {});
    let runtime = runtime();
    let first = runtime.block_on(provision_local_server(&harness.options));
    assert!(first.ok);
    let loaded_before = load_secrets(
        Path::new(&harness.paths.secrets_path),
        &harness.options.secrets,
    )
    .expect("load before");
    fs::remove_file(&harness.paths.config_path).expect("remove config");
    let second = runtime.block_on(provision_local_server(&harness.options));
    assert!(second.ok);
    assert_eq!(second.state.completed_steps, PROVISION_STEP_IDS.to_vec());
    let loaded_after = load_secrets(
        Path::new(&harness.paths.secrets_path),
        &harness.options.secrets,
    )
    .expect("load after");
    assert_eq!(
        loaded_after.record.cipher_key,
        loaded_before.record.cipher_key
    );
    assert_ne!(
        loaded_after.record.admin_token,
        loaded_before.record.admin_token
    );
    assert!(
        parse_config_facts(&fs::read_to_string(&harness.paths.config_path).expect("config"))
            .token_hash
            .is_some()
    );
}

#[test]
fn cancels_running_step_and_resumes_without_repeating_finished_steps() {
    let harness = create_harness("cancel", |_| {});
    harness.set_control(json!({"delayMs": {"migrate": 500}}));
    let token = CancelToken::new();
    let events: Arc<Mutex<Vec<ProvisionProgress>>> = Arc::new(Mutex::new(Vec::new()));
    let captured = events.clone();
    let cancel_token = token.clone();
    let mut options = harness.options.clone();
    options.signal = Some(token.clone());
    options.on_progress = Some(Arc::new(move |event| {
        captured.lock().expect("events").push(event.clone());
        if event.step == ProvisionStepId::Migrate
            && event.status == ProvisionProgressStatus::Started
        {
            cancel_token.cancel();
        }
    }));
    let runtime = runtime();
    let first = runtime.block_on(provision_local_server(&options));
    assert!(!first.ok);
    assert!(first.cancelled);
    assert_eq!(first.failed_step, Some(ProvisionStepId::Migrate));
    assert_eq!(
        first.error.as_ref().map(|error| error.code.as_str()),
        Some("cancelled")
    );
    assert_eq!(
        first.state.completed_steps,
        vec![ProvisionStepId::Check, ProvisionStepId::Config]
    );
    assert!(first.state.last_error.is_none());
    let stored = read_local_server_state(Path::new(&harness.paths.state_path));
    assert_eq!(
        stored.completed_steps,
        vec![ProvisionStepId::Check, ProvisionStepId::Config]
    );
    assert!(stored.last_error.is_none());
    assert!(events.lock().expect("events").iter().any(|event| {
        event.step == ProvisionStepId::Migrate && event.status == ProvisionProgressStatus::Failed
    }));
    let names = command_names(&harness.calls());
    assert!(!names.contains(&Some("model".to_string())));
    assert!(!names.contains(&Some("token".to_string())));
    assert!(!names.contains(&Some("org-show".to_string())));
    harness.set_control(json!({"delayMs": {}}));
    let resumed = runtime.block_on(provision_local_server(&harness.options));
    assert!(resumed.ok);
    assert_eq!(resumed.state.completed_steps, PROVISION_STEP_IDS.to_vec());
    let token_calls = harness
        .calls()
        .iter()
        .filter(|call| call.command.as_deref() == Some("token"))
        .count();
    assert_eq!(token_calls, 1);
}

#[test]
fn does_not_start_any_step_when_signal_is_already_aborted() {
    let harness = create_harness("pre-abort", |_| {});
    let token = CancelToken::new();
    token.cancel();
    let mut options = harness.options.clone();
    options.signal = Some(token);
    let runtime = runtime();
    let result = runtime.block_on(provision_local_server(&options));
    assert!(!result.ok);
    assert!(result.cancelled);
    assert!(result.steps.is_empty());
    assert!(result.state.completed_steps.is_empty());
    assert!(harness.calls().is_empty());
}

#[test]
fn check_fails_when_disk_is_below_minimum() {
    let harness = create_harness("disk", |options| {
        options.free_disk_bytes = Some(Arc::new(|_| Some(10)));
    });
    let runtime = runtime();
    let result = runtime.block_on(provision_local_server(&harness.options));
    assert!(!result.ok);
    assert_eq!(result.failed_step, Some(ProvisionStepId::Check));
    assert_eq!(
        result.error.as_ref().map(|error| error.code.as_str()),
        Some("insufficient_disk")
    );
    assert!(result.state.completed_steps.is_empty());
    assert!(
        fs::read_to_string(&harness.paths.state_path)
            .expect("state")
            .contains("free disk space")
    );
}

#[test]
fn check_fails_when_binary_is_missing() {
    let harness = create_harness("missing-bin", |options| {
        options.poph_binary = "/nonexistent/poph-binary".to_string();
    });
    let runtime = runtime();
    let result = runtime.block_on(provision_local_server(&harness.options));
    assert!(!result.ok);
    assert_eq!(result.failed_step, Some(ProvisionStepId::Check));
    assert_eq!(
        result.error.as_ref().map(|error| error.code.as_str()),
        Some("binary_unavailable")
    );
}

#[test]
fn check_fails_when_no_port_is_free() {
    let harness = create_harness("no-port", |options| {
        options.port_probe = Some(Arc::new(AlwaysBusy));
    });
    let runtime = runtime();
    let result = runtime.block_on(provision_local_server(&harness.options));
    assert!(!result.ok);
    assert_eq!(result.failed_step, Some(ProvisionStepId::Check));
    assert_eq!(
        result.error.as_ref().map(|error| error.code.as_str()),
        Some("no_free_port")
    );
}

#[test]
fn check_runs_doctor_when_configuration_exists() {
    let harness = create_harness("doctor", |_| {});
    let runtime = runtime();
    let first = runtime.block_on(provision_local_server(&harness.options));
    assert!(first.ok);
    let outcome = runtime.block_on(run_provision_step(ProvisionStepId::Check, &harness.options));
    assert!(outcome.ok);
    let names = command_names(&harness.calls());
    assert_eq!(
        names
            .iter()
            .filter(|name| name.as_deref() == Some("doctor"))
            .count(),
        1
    );
    assert_eq!(
        names
            .iter()
            .filter(|name| name.as_deref() == Some("version"))
            .count(),
        2
    );
}

#[test]
fn validates_organization_names_and_slugs() {
    let harness = create_harness("org-invalid", |options| {
        options.organization = Some(ProvisionOrganization {
            name: "Q".to_string(),
            slug: Some("Q Bad!".to_string()),
            department_name: None,
        });
    });
    let runtime = runtime();
    let result = runtime.block_on(provision_local_server(&harness.options));
    assert!(!result.ok);
    assert_eq!(result.failed_step, Some(ProvisionStepId::Organization));
    assert_eq!(
        result.error.as_ref().map(|error| error.code.as_str()),
        Some("invalid_organization")
    );
    assert_eq!(
        result.state.completed_steps,
        vec![
            ProvisionStepId::Check,
            ProvisionStepId::Config,
            ProvisionStepId::Migrate,
            ProvisionStepId::Model,
            ProvisionStepId::Token,
        ]
    );
    assert!(!command_names(&harness.calls()).contains(&Some("org-create".to_string())));
}

#[test]
fn derives_organization_slugs_like_the_cli() {
    assert_eq!(
        derive_organization_slug("My organization"),
        "my-organization"
    );
    assert_eq!(
        derive_organization_slug("Caf\u{00e9} S\u{00e3}o Paulo"),
        "cafe-sao-paulo"
    );
    assert_eq!(derive_organization_slug("  A -- B  "), "a-b");
    assert_eq!(derive_organization_slug(&"1234567890".repeat(10)).len(), 64);
    assert_eq!(derive_organization_slug("!!"), "");
    assert!(is_valid_organization_slug("acme-support"));
    assert!(!is_valid_organization_slug("ab"));
    assert!(!is_valid_organization_slug("Acme"));
    assert!(!is_valid_organization_slug("bad slug"));
}

#[test]
fn parses_config_facts_and_replaces_admin_section_idempotently() {
    let base = [
        "[server]",
        "address = \"127.0.0.1\"",
        "port = 7485",
        "",
        "[llm]",
        "model = \"m\"",
        "",
    ]
    .join("\n");
    let first = apply_token_hash(&base, "$argon2id$abc$def", "desktop");
    let facts = parse_config_facts(&first);
    assert_eq!(facts.port, Some(7485));
    assert_eq!(facts.token_hash.as_deref(), Some("$argon2id$abc$def"));
    assert_eq!(facts.token_label.as_deref(), Some("desktop"));
    let second = apply_token_hash(&first, "$argon2id$new$hash", "owner");
    let facts = parse_config_facts(&second);
    assert_eq!(facts.port, Some(7485));
    assert_eq!(facts.token_hash.as_deref(), Some("$argon2id$new$hash"));
    assert_eq!(facts.token_label.as_deref(), Some("owner"));
    assert_eq!(second.matches("[admin]").count(), 1);
    assert!(second.contains("[llm]"));
    assert!(second.contains("model = \"m\""));
    assert!(!second.contains("$argon2id$abc$def"));
}

#[test]
fn reads_and_writes_state_with_validation_and_0600_permissions() {
    let harness = create_harness("state-rw", |_| {});
    assert_eq!(
        read_local_server_state(Path::new(&harness.paths.state_path)),
        LocalServerState::empty()
    );
    fs::write(&harness.paths.state_path, "not json").expect("write");
    assert!(
        read_local_server_state(Path::new(&harness.paths.state_path))
            .completed_steps
            .is_empty()
    );
    let state = LocalServerState {
        status: LocalServerStatus::Failed,
        port: Some(7482),
        version: Some("0.1.0".to_string()),
        last_error: Some("boom".to_string()),
        updated_at: Some("2026-12-20T00:00:00.000Z".to_string()),
        completed_steps: vec![ProvisionStepId::Token, ProvisionStepId::Check],
    };
    write_local_server_state(Path::new(&harness.paths.state_path), &state).expect("write state");
    #[cfg(unix)]
    assert_eq!(mode_of(Path::new(&harness.paths.state_path)), 0o600);
    let read = read_local_server_state(Path::new(&harness.paths.state_path));
    assert_eq!(read.status, LocalServerStatus::Failed);
    assert_eq!(read.port, Some(7482));
    assert_eq!(read.version.as_deref(), Some("0.1.0"));
    assert_eq!(read.last_error.as_deref(), Some("boom"));
    assert_eq!(read.updated_at.as_deref(), Some("2026-12-20T00:00:00.000Z"));
    assert_eq!(
        read.completed_steps,
        vec![ProvisionStepId::Check, ProvisionStepId::Token]
    );
}

type LlmSeen = Arc<Mutex<Vec<(String, Vec<(String, String)>, Duration)>>>;

struct RecordingLlmClient {
    seen: LlmSeen,
    response: Result<HttpResponse, HttpError>,
}

impl LlmHttpClient for RecordingLlmClient {
    fn get(
        &self,
        url: &str,
        headers: &[(String, String)],
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        self.seen
            .lock()
            .expect("seen")
            .push((url.to_string(), headers.to_vec(), timeout));
        self.response.clone()
    }
}

fn fake_client(
    seen: LlmSeen,
    response: Result<HttpResponse, HttpError>,
) -> Arc<RecordingLlmClient> {
    Arc::new(RecordingLlmClient { seen, response })
}

#[test]
fn llm_test_uses_get_models_with_five_second_default_timeout() {
    assert_eq!(LLM_TEST_TIMEOUT_MS, 5000);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let client = fake_client(
        seen.clone(),
        Ok(HttpResponse {
            status: 200,
            body: "{\"data\":[{\"id\":\"a\"},{\"id\":\"b\"}]}".to_string(),
        }),
    );
    let runtime = runtime();
    let result = runtime.block_on(test_llm_connection(
        LlmConnectionOptions::new("https://api.example.test/v1/")
            .with_api_key("sk-connection-secret")
            .with_client(client),
    ));
    assert_eq!(
        result,
        LlmConnectionResult::Ok {
            status: 200,
            model_count: Some(2),
        }
    );
    let seen = seen.lock().expect("seen").clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].0, "https://api.example.test/v1/models");
    assert_eq!(seen[0].2, Duration::from_millis(5000));
    let headers = &seen[0].1;
    assert!(
        headers
            .iter()
            .any(|(name, value)| name == "Authorization" && value == "Bearer sk-connection-secret")
    );
    assert!(
        headers
            .iter()
            .any(|(name, value)| name == "Accept" && value == "application/json")
    );
}

#[test]
fn llm_test_omits_authorization_when_no_key_is_configured() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let client = fake_client(
        seen.clone(),
        Ok(HttpResponse {
            status: 200,
            body: "{}".to_string(),
        }),
    );
    let runtime = runtime();
    let result = runtime.block_on(test_llm_connection(
        LlmConnectionOptions::new("http://127.0.0.1:9/v1").with_client(client),
    ));
    assert_eq!(
        result,
        LlmConnectionResult::Ok {
            status: 200,
            model_count: None,
        }
    );
    let seen = seen.lock().expect("seen").clone();
    assert!(!seen[0].1.iter().any(|(name, _)| name == "Authorization"));
}

#[test]
fn llm_test_reports_http_errors_without_exposing_the_key() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let client = fake_client(
        seen,
        Ok(HttpResponse {
            status: 401,
            body: "nope".to_string(),
        }),
    );
    let runtime = runtime();
    let result = runtime.block_on(test_llm_connection(
        LlmConnectionOptions::new("https://api.example.test/v1")
            .with_api_key("sk-connection-secret")
            .with_client(client),
    ));
    let LlmConnectionResult::Err(failure) = result else {
        panic!("expected failure");
    };
    assert_eq!(failure.code, LlmConnectionErrorCode::HttpError);
    assert_eq!(failure.status, Some(401));
    assert_eq!(failure.message, "provider answered HTTP 401");
    assert!(!format!("{failure:?}").contains("sk-connection-secret"));
}

#[test]
fn llm_test_reports_unreachable_providers_without_exposing_the_key() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let client = fake_client(
        seen,
        Err(HttpError::new(
            HttpErrorKind::Unreachable,
            "connect failed for sk-connection-secret",
        )),
    );
    let runtime = runtime();
    let result = runtime.block_on(test_llm_connection(
        LlmConnectionOptions::new("https://api.example.test/v1")
            .with_api_key("sk-connection-secret")
            .with_client(client),
    ));
    let LlmConnectionResult::Err(failure) = result else {
        panic!("expected failure");
    };
    assert_eq!(failure.code, LlmConnectionErrorCode::Unreachable);
    assert!(failure.message.contains("[hidden]"));
    assert!(!failure.message.contains("sk-connection-secret"));
}

#[test]
fn llm_test_times_out_a_hanging_request() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let client = fake_client(
        seen,
        Err(HttpError::new(HttpErrorKind::Timeout, "request timed out")),
    );
    let runtime = runtime();
    let started = Instant::now();
    let result = runtime.block_on(test_llm_connection(
        LlmConnectionOptions::new("https://api.example.test/v1")
            .with_api_key("sk-connection-secret")
            .with_timeout_ms(30)
            .with_client(client),
    ));
    let LlmConnectionResult::Err(failure) = result else {
        panic!("expected failure");
    };
    assert_eq!(failure.code, LlmConnectionErrorCode::Timeout);
    assert!(failure.message.contains("timed out after 30 ms"));
    assert!(started.elapsed() < Duration::from_millis(2000));
}

#[test]
fn llm_test_rejects_malformed_provider_addresses() {
    let runtime = runtime();
    for url_base in [
        "",
        "not-a-url",
        "ftp://host/v1",
        "https://user:pass@host/v1",
    ] {
        let result = runtime.block_on(test_llm_connection(LlmConnectionOptions::new(url_base)));
        assert_eq!(
            result.code(),
            Some(LlmConnectionErrorCode::InvalidUrl),
            "{url_base}"
        );
    }
}

#[test]
fn llm_test_performs_real_get_against_local_stub() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let captured: Arc<Mutex<(Option<String>, Option<String>)>> = Arc::new(Mutex::new((None, None)));
    let server_capture = captured.clone();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut request = Vec::new();
        let mut buffer = [0u8; 1024];
        loop {
            let count = stream.read(&mut buffer).unwrap_or(0);
            if count == 0 {
                break;
            }
            request.extend_from_slice(&buffer[..count]);
            if request.windows(4).any(|window| window == b"\r\n\r\n") {
                break;
            }
        }
        let text = String::from_utf8_lossy(&request).to_string();
        let mut lines = text.lines();
        let first = lines.next().unwrap_or("");
        let path = first.split_whitespace().nth(1).map(str::to_string);
        let mut authorization = None;
        for line in lines {
            if let Some((name, value)) = line.split_once(':')
                && name.eq_ignore_ascii_case("authorization")
            {
                authorization = Some(value.trim().to_string());
            }
        }
        *server_capture.lock().expect("capture") = (path, authorization);
        let body = "{\"data\":[{\"id\":\"stub\"}]}";
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes());
    });
    let runtime = runtime();
    let result = runtime.block_on(test_llm_connection(
        LlmConnectionOptions::new(format!("http://127.0.0.1:{port}/v1"))
            .with_api_key("sk-local-stub"),
    ));
    server.join().expect("server thread");
    assert_eq!(
        result,
        LlmConnectionResult::Ok {
            status: 200,
            model_count: Some(1),
        }
    );
    let (path, authorization) = captured.lock().expect("capture").clone();
    assert_eq!(path.as_deref(), Some("/v1/models"));
    assert_eq!(authorization.as_deref(), Some("Bearer sk-local-stub"));
}
