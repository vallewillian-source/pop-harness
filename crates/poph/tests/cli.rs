use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const CIPHER_SENTINEL: &str = "SENTINELA-CIFRA-7f3a";
const LLM_SENTINEL: &str = "SENTINELA-LLM-91bc";
const JEV_SENTINEL: &str = "SENTINELA-JEV-204d";
const TRANSCRIPTION_SENTINEL: &str = "SENTINELA-TRANSCRICAO-55e1";

fn test_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("poph-cli-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("creates test folder");
    dir
}

fn poph(current_dir: &Path, args: &[&str], variables: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_poph"));
    command.args(args).current_dir(current_dir).env_clear();
    for (key, value) in variables {
        command.env(key, value);
    }
    command.output().expect("executa o poph")
}

fn full_environment(dir: &Path) -> Vec<(&'static str, String)> {
    vec![
        (
            "POPH_DATA_DIRECTORY",
            dir.join("data").display().to_string(),
        ),
        ("POPH_CIPHER_KEY", CIPHER_SENTINEL.to_owned()),
        ("LLM_API_KEY", LLM_SENTINEL.to_owned()),
    ]
}

fn as_refs<'a>(pairs: &'a [(&'static str, String)]) -> Vec<(&'a str, &'a str)> {
    pairs.iter().map(|(k, v)| (*k, v.as_str())).collect()
}

fn text(output: &[u8]) -> String {
    String::from_utf8_lossy(output).into_owned()
}

fn without_sentinels(output: &str) {
    for sentinel in [CIPHER_SENTINEL, LLM_SENTINEL, JEV_SENTINEL] {
        assert!(
            !output.contains(sentinel),
            "secret leaked in the output: {output}"
        );
    }
}

#[test]
fn version_and_help_keep_working() {
    let dir = test_dir("version");
    let version = poph(&dir, &["--version"], &[]);
    assert!(version.status.success());
    assert_eq!(
        text(&version.stdout).trim(),
        format!("poph {}", env!("CARGO_PKG_VERSION"))
    );

    let help = poph(&dir, &["--help"], &[]);
    assert!(help.status.success());
    assert!(text(&help.stdout).contains("doctor"));
}

#[test]
fn missing_command_shows_help_and_exits_two() {
    let dir = test_dir("no-command");
    let output = poph(&dir, &[], &[]);
    assert_eq!(output.status.code(), Some(2));
    assert!(text(&output.stderr).contains("doctor"));
}

#[test]
fn doctor_with_correct_environment_exits_zero_and_shows_no_secret() {
    let dir = test_dir("ok");
    let environment = full_environment(&dir);
    let output = poph(&dir, &["doctor"], &as_refs(&environment));
    let stdout = text(&output.stdout);
    assert_eq!(output.status.code(), Some(0), "stdout: {stdout}");
    assert!(stdout.contains("Environment ready"), "stdout: {stdout}");
    assert!(stdout.contains("variable POPH_CIPHER_KEY: set"));
    without_sentinels(&stdout);
    without_sentinels(&text(&output.stderr));
}

#[test]
fn doctor_json_is_valid_and_shows_no_secret() {
    let dir = test_dir("json");
    let environment = full_environment(&dir);
    let output = poph(&dir, &["doctor", "--json"], &as_refs(&environment));
    let stdout = text(&output.stdout);
    assert_eq!(output.status.code(), Some(0), "stdout: {stdout}");
    without_sentinels(&stdout);
    let json: serde_json::Value = serde_json::from_str(&stdout).expect("stdout is valid JSON");
    assert_eq!(json["report_version"], 1);
    assert_eq!(json["status"], "ok");
}

#[test]
fn missing_required_variable_exits_nonzero_and_names_it() {
    let dir = test_dir("no-cipher");
    let mut environment = full_environment(&dir);
    environment.retain(|(k, _)| *k != "POPH_CIPHER_KEY");
    let output = poph(&dir, &["doctor"], &as_refs(&environment));
    let stdout = text(&output.stdout);
    assert_ne!(output.status.code(), Some(0));
    assert!(stdout.contains("POPH_CIPHER_KEY"), "stdout: {stdout}");
    assert!(stdout.contains("error(s) to fix"), "stdout: {stdout}");
    without_sentinels(&stdout);
}

#[test]
fn secrets_do_not_leak_in_log_even_at_trace_level_and_json() {
    let dir = test_dir("log");
    let mut environment = full_environment(&dir);
    environment.push(("TYPESAFE_API_KEY", JEV_SENTINEL.to_owned()));
    environment.push(("POPH_JEV_ACTIVE", "true".to_owned()));
    environment.push(("POPH_LOG_LEVEL", "trace".to_owned()));
    environment.push(("POPH_LOG_FORMAT", "json".to_owned()));
    let output = poph(&dir, &["doctor", "--json"], &as_refs(&environment));
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains("doctor check"),
        "the trace log should have events: {stderr}"
    );
    for line in stderr.lines().filter(|l| !l.trim().is_empty()) {
        serde_json::from_str::<serde_json::Value>(line)
            .unwrap_or_else(|error| panic!("log line is not JSON ({error}): {line}"));
    }
    without_sentinels(&stderr);
    without_sentinels(&text(&output.stdout));
}

#[test]
fn invalid_toml_names_file_and_key_and_exits_nonzero() {
    let dir = test_dir("toml");
    let file = dir.join("poph.toml");
    fs::write(&file, "[server]\nportaa = 2000\n").expect("writes");
    let environment = full_environment(&dir);
    let path = file.display().to_string();
    let args = ["--config", path.as_str(), "doctor"];
    let output = poph(&dir, &args, &as_refs(&environment));
    let stdout = text(&output.stdout);
    assert_ne!(output.status.code(), Some(0));
    assert!(stdout.contains(&path), "missing the file: {stdout}");
    assert!(
        stdout.contains("server.portaa"),
        "missing the key: {stdout}"
    );
    without_sentinels(&stdout);
}

#[test]
fn file_and_environment_precedence_shows_in_doctor() {
    let dir = test_dir("precedence");
    let file = dir.join("poph.toml");
    fs::write(&file, "[data]\ndirectory = \"do-arquivo\"\n").expect("writes");
    let path = file.display().to_string();
    let args = ["--config", path.as_str(), "doctor", "--json"];
    let environment = full_environment(&dir);
    let output = poph(&dir, &args, &as_refs(&environment));
    let stdout = text(&output.stdout);
    let json: serde_json::Value = serde_json::from_str(&stdout).expect("JSON");
    let data_dir = json["checks"]
        .as_array()
        .expect("lista")
        .iter()
        .find(|v| v["name"] == "data folder")
        .expect("has a data folder")["detail"]
        .as_str()
        .expect("texto")
        .to_owned();
    assert!(data_dir.contains("data"), "detail: {data_dir}");
    assert!(
        !data_dir.contains("do-arquivo"),
        "file won over the environment: {data_dir}"
    );
}

#[test]
fn doctor_reports_transcription_off_missing_key_and_configured_without_leaking_the_key() {
    let dir = test_dir("transcription-doctor");
    let off_environment = full_environment(&dir);
    let off = poph(&dir, &["doctor"], &as_refs(&off_environment));
    let off_output = text(&off.stdout);
    assert_eq!(off.status.code(), Some(0), "output: {off_output}");
    assert!(
        off_output.contains("transcription: off"),
        "output: {off_output}"
    );
    assert!(
        off_output.contains("Environment ready"),
        "output: {off_output}"
    );

    let file = dir.join("poph.toml");
    fs::write(
        &file,
        "[transcription]\nurl_base = \"https://openrouter.ai/api/v1\"\nkey_env = \"OPENROUTER_API_KEY\"\nmodel = \"openai/whisper-large-v3-turbo\"\nzero_data_retention = true\n",
    )
    .expect("writes");
    let path = file.display().to_string();
    let args = ["--config", path.as_str(), "doctor"];

    let missing_environment = full_environment(&dir);
    let missing = poph(&dir, &args, &as_refs(&missing_environment));
    let missing_output = text(&missing.stdout);
    assert_eq!(missing.status.code(), Some(0), "output: {missing_output}");
    assert!(
        missing_output.contains("transcription: key OPENROUTER_API_KEY missing"),
        "output: {missing_output}"
    );
    assert!(
        missing_output.contains("Environment ready"),
        "output: {missing_output}"
    );

    let mut configured_environment = full_environment(&dir);
    configured_environment.push(("OPENROUTER_API_KEY", TRANSCRIPTION_SENTINEL.to_owned()));
    let configured = poph(&dir, &args, &as_refs(&configured_environment));
    let configured_output = text(&configured.stdout);
    assert_eq!(
        configured.status.code(),
        Some(0),
        "output: {configured_output}"
    );
    assert!(
        configured_output.contains("transcription: configured"),
        "output: {configured_output}"
    );
    assert!(
        configured_output.contains("openai/whisper-large-v3-turbo"),
        "output: {configured_output}"
    );
    assert!(
        !configured_output.contains(TRANSCRIPTION_SENTINEL),
        "key leaked in stdout: {configured_output}"
    );
    assert!(
        !text(&configured.stderr).contains(TRANSCRIPTION_SENTINEL),
        "key leaked in stderr"
    );
}

#[test]
fn migrate_creates_databases_and_is_idempotent() {
    let dir = test_dir("migrate");
    let environment = full_environment(&dir);

    let first = poph(&dir, &["migrate"], &as_refs(&environment));
    let output = text(&first.stdout);
    assert_eq!(first.status.code(), Some(0), "output: {output}");
    let target = poph_store::harness_target_version();
    assert!(
        output.contains(&format!("version 0 → {target}")),
        "output: {output}"
    );
    assert!(output.contains("0001_schema_initial"), "output: {output}");
    assert!(
        output.contains("0003_message_origin_author"),
        "output: {output}"
    );
    assert!(
        output.contains("0002_inbox_next_attempt"),
        "output: {output}"
    );
    assert!(
        dir.join("data").join("harness.db").is_file(),
        "harness.db was not created"
    );
    without_sentinels(&output);

    let second = poph(&dir, &["migrate", "--json"], &as_refs(&environment));
    let json: serde_json::Value =
        serde_json::from_str(&text(&second.stdout)).expect("JSON do migrate");
    assert_eq!(second.status.code(), Some(0));
    assert_eq!(json["ja_estava_em_dia"], true);
    let schema_version = poph_store::harness_target_version();
    assert_eq!(
        json["harness"]["version_after"].as_u64(),
        Some(u64::from(schema_version))
    );
    assert_eq!(json["rag"]["version_after"], 0);
    assert_eq!(
        json["harness"]["aplicadas"].as_array().map(Vec::len),
        Some(0)
    );

    let doctor = poph(&dir, &["doctor"], &as_refs(&environment));
    let output = text(&doctor.stdout);
    assert_eq!(doctor.status.code(), Some(0), "output: {output}");
    assert!(
        output.contains(&format!("schema version {schema_version}")),
        "output: {output}"
    );
    without_sentinels(&output);
}
