use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use poph_types::{DomainError, HarnessConfig, Secret};
use serde::Deserialize;
use thiserror::Error;
use toml::{Table, Value};

pub type Environment = BTreeMap<String, String>;

pub const VAR_CONFIG: &str = "POPH_CONFIG";

pub const DEFAULT_FILE: &str = "poph.toml";

pub const VAR_CLUSTER: &str = "POPH_CLUSTER";

pub const CLUSTER_FILE: &str = "cluster.toml";

pub const VAR_CLUSTER_SECRET: &str = "POPH_CLUSTER_SECRET";

pub const VAR_CIPHER: &str = "POPH_CIPHER_KEY";

pub const VAR_LLM_KEY_DEFAULT: &str = "LLM_API_KEY";

pub const VAR_TYPESAFE: &str = "TYPESAFE_API_KEY";

pub const VAR_EVOLUTION: &str = "EVOLUTION_API_KEY";

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("configuration file not found: {}", .0.display())]
    MissingFile(PathBuf),

    #[error("could not read the configuration file {}: {reason}", .file.display())]
    Read { file: PathBuf, reason: String },

    #[error("{}: TOML syntax error: {reason}", .file.display())]
    Syntax { file: PathBuf, reason: String },

    #[error("{origin}: invalid key `{key}`: {reason}")]
    Key {
        origin: String,
        key: String,
        reason: String,
    },

    #[error("{variable}: invalid value ({reason})")]
    Environment {
        variable: &'static str,
        reason: String,
    },

    #[error("invalid configuration: {0}")]
    Validation(#[from] DomainError),

    #[error("internal error while building the configuration: {0}")]
    Internal(String),
}

#[derive(Debug, Clone, Default)]
pub struct Secrets {
    pub cipher: Option<Secret>,

    pub typesafe: Option<Secret>,

    pub evolution: Option<Secret>,
}

#[derive(Debug, Clone, Copy)]
enum Kind {
    Text,
    Integer,
    Boolean,
}

const CONFIG_VARIABLES: &[(&str, &[&str], Kind)] = &[
    ("POPH_SERVER_ADDRESS", &["server", "address"], Kind::Text),
    ("POPH_SERVER_PORT", &["server", "port"], Kind::Integer),
    ("POPH_DATA_DIRECTORY", &["data", "directory"], Kind::Text),
    ("POPH_DATA_MODELS", &["data", "models"], Kind::Text),
    ("POPH_LOG_LEVEL", &["log", "level"], Kind::Text),
    ("POPH_LOG_FORMAT", &["log", "format"], Kind::Text),
    ("POPH_RETENTION_DAYS", &["retention", "days"], Kind::Integer),
    ("POPH_LLM_URL_BASE", &["llm", "url_base"], Kind::Text),
    ("POPH_LLM_MODEL", &["llm", "model"], Kind::Text),
    ("POPH_JEV_ACTIVE", &["jev", "active"], Kind::Boolean),
    ("POPH_JEV_URL_BASE", &["jev", "url_base"], Kind::Text),
    (
        "POPH_EVOLUTION_URL_BASE",
        &["evolution", "url_base"],
        Kind::Text,
    ),
    (
        "POPH_EVOLUTION_WEBHOOK_BASE_URL",
        &["evolution", "webhook_base_url"],
        Kind::Text,
    ),
    (
        "POPH_EVOLUTION_INBOUND",
        &["evolution", "inbound"],
        Kind::Text,
    ),
    ("POPH_FLOWS_ACTIVE", &["flows", "active"], Kind::Boolean),
    (
        "POPH_FLOWS_MAX_FLOWS_PER_ORG",
        &["flows", "max_flows_per_org"],
        Kind::Integer,
    ),
    (
        "POPH_FLOWS_MAX_SOURCE_BYTES",
        &["flows", "max_source_bytes"],
        Kind::Integer,
    ),
    (
        "POPH_FLOWS_MAX_NODES",
        &["flows", "max_nodes"],
        Kind::Integer,
    ),
    (
        "POPH_FLOWS_MAX_DATA_BYTES",
        &["flows", "max_data_bytes"],
        Kind::Integer,
    ),
    (
        "POPH_FLOWS_MAX_TICKS_RULE",
        &["flows", "max_rule_ticks"],
        Kind::Integer,
    ),
    (
        "POPH_FLOWS_MAX_HEAP_RULE",
        &["flows", "max_rule_heap"],
        Kind::Integer,
    ),
    (
        "POPH_FLOWS_MAX_DECISION_JUMPS",
        &["flows", "max_decision_jumps"],
        Kind::Integer,
    ),
    (
        "POPH_FLOWS_CACHE_REVISIONS_MB",
        &["flows", "revision_cache_mb"],
        Kind::Integer,
    ),
    (
        "POPH_AUTO_CLOSE_ENABLED",
        &["auto_close", "enabled"],
        Kind::Boolean,
    ),
    (
        "POPH_AUTO_CLOSE_INTERVAL_MINUTES",
        &["auto_close", "interval_minutes"],
        Kind::Integer,
    ),
    (
        "POPH_AUTO_CLOSE_INACTIVITY_MINUTES",
        &["auto_close", "inactivity_minutes"],
        Kind::Integer,
    ),
    (
        "POPH_AUTO_CLOSE_MAX_PER_CYCLE",
        &["auto_close", "max_per_cycle"],
        Kind::Integer,
    ),
    ("POPH_MCP_ENABLED", &["mcp", "enabled"], Kind::Boolean),
    (
        "POPH_MCP_PUBLIC_BASE_URL",
        &["mcp", "public_base_url"],
        Kind::Text,
    ),
    (
        "POPH_MCP_RATE_LIMIT_PER_MINUTE",
        &["mcp", "rate_limit_per_minute"],
        Kind::Integer,
    ),
    (
        "POPH_MCP_WRITE_RATE_LIMIT_PER_MINUTE",
        &["mcp", "write_rate_limit_per_minute"],
        Kind::Integer,
    ),
    (
        "POPH_MCP_MAX_RESULT_CHARS",
        &["mcp", "max_result_chars"],
        Kind::Integer,
    ),
    (
        "POPH_MCP_MAX_INLINE_BYTES",
        &["mcp", "max_inline_bytes"],
        Kind::Integer,
    ),
    (
        "POPH_MCP_MAX_UPLOAD_BYTES",
        &["mcp", "max_upload_bytes"],
        Kind::Integer,
    ),
    (
        "POPH_UI_DEFAULT_LOCALE",
        &["ui", "default_locale"],
        Kind::Text,
    ),
    (
        "POPH_UPDATE_CHECK",
        &["update_check", "enabled"],
        Kind::Boolean,
    ),
];

#[derive(Debug, Clone)]
struct Source {
    origin: String,
    path: Vec<String>,
    value: Value,
}

pub fn resolve_file(
    flag: Option<&Path>,
    environment: &Environment,
    current_dir: &Path,
) -> Option<PathBuf> {
    if let Some(path) = flag {
        return Some(path.to_path_buf());
    }
    if let Some(path) = environment
        .get(VAR_CONFIG)
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
    {
        return Some(PathBuf::from(path));
    }
    let default_path = current_dir.join(DEFAULT_FILE);
    default_path.is_file().then_some(default_path)
}

pub fn load(file: Option<&Path>, environment: &Environment) -> Result<HarnessConfig, ConfigError> {
    load_with(file, environment, false)
}

pub fn load_managed_base(
    file: Option<&Path>,
    environment: &Environment,
) -> Result<HarnessConfig, ConfigError> {
    load_with(file, environment, true)
}

fn load_with(
    file: Option<&Path>,
    environment: &Environment,
    allow_partial_llm_endpoint: bool,
) -> Result<HarnessConfig, ConfigError> {
    let base = defaults_as_table()?;
    let mut sources = Vec::new();
    if let Some(path) = file {
        sources.extend(file_sources(path)?);
    }
    sources.extend(environment_sources(environment)?);

    let mut merged = base.clone();
    for source in &sources {
        set_value(&mut merged, &source.path, source.value.clone());
    }
    let config = match HarnessConfig::deserialize(Value::Table(merged)) {
        Ok(config) => config,
        Err(_) => return Err(find_invalid_source(&base, &sources)),
    };
    if allow_partial_llm_endpoint {
        config.validate_managed_base()?;
    } else {
        config.validate()?;
    }
    Ok(config)
}

pub fn cluster_path(
    environment: &Environment,
    config_file: Option<&Path>,
    current_dir: &Path,
) -> PathBuf {
    if let Some(path) = environment
        .get(VAR_CLUSTER)
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
    {
        return PathBuf::from(path);
    }
    let directory = config_file
        .and_then(Path::parent)
        .filter(|directory| !directory.as_os_str().is_empty())
        .unwrap_or(current_dir);
    directory.join(CLUSTER_FILE)
}

pub fn cluster_secret(environment: &Environment) -> Option<Secret> {
    read_secret(environment, VAR_CLUSTER_SECRET)
}

pub fn secrets(environment: &Environment) -> Secrets {
    Secrets {
        cipher: read_secret(environment, VAR_CIPHER),
        typesafe: read_secret(environment, VAR_TYPESAFE),
        evolution: read_secret(environment, VAR_EVOLUTION),
    }
}

pub fn llm_key(environment: &Environment, key_env: &str) -> Option<Secret> {
    read_secret(environment, key_env)
}

pub fn llm_overrides(
    file: Option<&Path>,
    environment: &Environment,
) -> Result<poph_server::instance_settings::LlmOverrides, ConfigError> {
    use poph_server::instance_settings::{LlmOverrides, OverrideSource};

    let mut overrides = LlmOverrides::default();
    if let Some(path) = file {
        for source in file_sources(path)? {
            match source.path.as_slice() {
                [section, key] if section == "llm" && key == "url_base" => {
                    overrides.url_base = Some(OverrideSource::File);
                }
                [section, key] if section == "llm" && key == "model" => {
                    overrides.model = Some(OverrideSource::File);
                }
                [section, key] if section == "llm" && key == "key_env" => {
                    overrides.key_env = Some(OverrideSource::File);
                }
                _ => {}
            }
        }
    }
    for source in environment_sources(environment)? {
        match source.path.as_slice() {
            [section, key] if section == "llm" && key == "url_base" => {
                overrides.url_base = Some(OverrideSource::Environment);
            }
            [section, key] if section == "llm" && key == "model" => {
                overrides.model = Some(OverrideSource::Environment);
            }
            _ => {}
        }
    }
    Ok(overrides)
}

fn read_secret(environment: &Environment, variable: &str) -> Option<Secret> {
    environment
        .get(variable)
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
        .map(|v| Secret::new(v.to_owned()))
}

fn defaults_as_table() -> Result<Table, ConfigError> {
    match Value::try_from(HarnessConfig::default()) {
        Ok(Value::Table(table)) => Ok(table),
        Ok(other) => Err(ConfigError::Internal(format!(
            "defaults became {} instead of a table",
            other.type_str()
        ))),
        Err(error) => Err(ConfigError::Internal(error.to_string())),
    }
}

fn file_sources(path: &Path) -> Result<Vec<Source>, ConfigError> {
    if !path.exists() {
        return Err(ConfigError::MissingFile(path.to_path_buf()));
    }
    let text = fs::read_to_string(path).map_err(|error| ConfigError::Read {
        file: path.to_path_buf(),
        reason: error.to_string(),
    })?;
    let table: Table = toml::from_str(&text).map_err(|error| ConfigError::Syntax {
        file: path.to_path_buf(),
        reason: error.to_string(),
    })?;
    let origin = path.display().to_string();
    let mut leaves = Vec::new();
    flatten(&table, &mut Vec::new(), &mut leaves);
    Ok(leaves
        .into_iter()
        .map(|(path, value)| Source {
            origin: origin.clone(),
            path,
            value,
        })
        .collect())
}

fn flatten(table: &Table, prefix: &mut Vec<String>, output: &mut Vec<(Vec<String>, Value)>) {
    for (key, value) in table {
        prefix.push(key.clone());
        match value {
            Value::Table(sub) => flatten(sub, prefix, output),
            _ => output.push((prefix.clone(), value.clone())),
        }
        prefix.pop();
    }
}

fn environment_sources(environment: &Environment) -> Result<Vec<Source>, ConfigError> {
    let mut sources = Vec::new();
    for (variable, path, kind) in CONFIG_VARIABLES {
        let Some(text) = environment
            .get(*variable)
            .map(|v| v.trim())
            .filter(|v| !v.is_empty())
        else {
            continue;
        };
        let value =
            match kind {
                Kind::Text => Value::String(text.to_owned()),
                Kind::Integer => text.parse::<i64>().map(Value::Integer).map_err(|_| {
                    ConfigError::Environment {
                        variable,
                        reason: "expected an integer".to_owned(),
                    }
                })?,
                Kind::Boolean => match text {
                    "true" => Value::Boolean(true),
                    "false" => Value::Boolean(false),
                    _ => {
                        return Err(ConfigError::Environment {
                            variable,
                            reason: "use true or false".to_owned(),
                        });
                    }
                },
            };
        sources.push(Source {
            origin: (*variable).to_owned(),
            path: path.iter().map(|p| (*p).to_owned()).collect(),
            value,
        });
    }
    Ok(sources)
}

fn set_value(table: &mut Table, path: &[String], value: Value) {
    match path {
        [] => {}
        [last] => {
            table.insert(last.clone(), value);
        }
        [first, rest @ ..] => {
            let entry = table
                .entry(first.clone())
                .or_insert_with(|| Value::Table(Table::new()));
            if let Value::Table(sub) = entry {
                set_value(sub, rest, value);
            }
        }
    }
}

fn find_invalid_source(base: &Table, sources: &[Source]) -> ConfigError {
    for source in sources {
        let mut candidate = base.clone();
        set_value(&mut candidate, &source.path, source.value.clone());
        if let Err(error) = HarnessConfig::deserialize(Value::Table(candidate)) {
            return ConfigError::Key {
                origin: source.origin.clone(),
                key: source.path.join("."),
                reason: error.to_string(),
            };
        }
    }
    ConfigError::Internal(
        "the configuration did not read, but no single key explains the error".to_owned(),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use poph_types::JevGates;

    use super::*;

    fn temp_dir() -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let directory =
            std::env::temp_dir().join(format!("poph-config-{}-{n}", std::process::id()));
        fs::create_dir_all(&directory).expect("creates test folder");
        directory
    }

    fn file(content: &str) -> PathBuf {
        let path = temp_dir().join("poph.toml");
        fs::write(&path, content).expect("writes test file");
        path
    }

    fn env(pairs: &[(&str, &str)]) -> Environment {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn defaults_without_file_or_environment() {
        let cfg = load(None, &Environment::new()).expect("carrega");
        assert_eq!(cfg, HarnessConfig::default());
    }

    #[test]
    fn environment_overrides_file_and_file_overrides_defaults() {
        let path = file(
            "[server]\nport = 2000\n\n[log]\nlevel = \"debug\"\n\n[llm]\nurl_base = \"https://api.example.test/v1\"\nmodel = \"model-from-file\"\n",
        );
        let environment = env(&[("POPH_SERVER_PORT", "3000")]);
        let cfg = load(Some(&path), &environment).expect("carrega");

        assert_eq!(cfg.server.port, 3000);

        assert_eq!(cfg.log.level, "debug");
        assert_eq!(cfg.llm.model, "model-from-file");

        assert_eq!(cfg.retention.days, 30);
        assert_eq!(cfg.limits.concurrent_turns, 200);
    }

    #[test]
    fn empty_environment_variable_does_not_override() {
        let path = file("[server]\nport = 2001\n");
        let cfg = load(Some(&path), &env(&[("POPH_SERVER_PORT", "  ")])).expect("carrega");
        assert_eq!(cfg.server.port, 2001);
    }

    #[test]
    fn invalid_toml_syntax_reports_file() {
        let path = file("[servidor\nport = 2000\n");
        match load(Some(&path), &Environment::new()) {
            Err(ConfigError::Syntax { file, reason }) => {
                assert_eq!(file, path);
                assert!(!reason.is_empty());
            }
            other => panic!("expected syntax error, got {other:?}"),
        }
    }

    #[test]
    fn unknown_key_reports_file_and_key() {
        let path = file("[server]\nportaa = 2000\n");
        match load(Some(&path), &Environment::new()) {
            Err(ConfigError::Key { origin, key, .. }) => {
                assert_eq!(origin, path.display().to_string());
                assert_eq!(key, "server.portaa");
            }
            other => panic!("expected key error, got {other:?}"),
        }
    }

    #[test]
    fn invalid_file_value_type_reports_key() {
        let path = file("[server]\nport = \"abc\"\n");
        match load(Some(&path), &Environment::new()) {
            Err(ConfigError::Key { key, .. }) => assert_eq!(key, "server.port"),
            other => panic!("expected key error, got {other:?}"),
        }
    }

    #[test]
    fn invalid_environment_integer_reports_variable() {
        match load(None, &env(&[("POPH_SERVER_PORT", "abc")])) {
            Err(ConfigError::Environment { variable, .. }) => {
                assert_eq!(variable, "POPH_SERVER_PORT")
            }
            other => panic!("expected variable error, got {other:?}"),
        }
    }

    #[test]
    fn out_of_range_environment_port_fails_validation() {
        match load(None, &env(&[("POPH_SERVER_PORT", "80")])) {
            Err(ConfigError::Validation(DomainError::Validation { field, .. })) => {
                assert_eq!(field, "server.port")
            }
            other => panic!("expected validation error, got {other:?}"),
        }
    }

    #[test]
    fn missing_explicit_file_reports_path() {
        let path = temp_dir().join("does-not-exist.toml");
        assert!(matches!(
            load(Some(&path), &Environment::new()),
            Err(ConfigError::MissingFile(_))
        ));
    }

    #[test]
    fn evolution_requires_a_section() {
        let without_section = load(None, &Environment::new()).expect("carrega");
        assert!(without_section.evolution.is_none());
        let path = file("[evolution]\nurl_base = \"https://evo.example.test\"\n");
        let with_section = load(Some(&path), &Environment::new()).expect("carrega");
        assert_eq!(
            with_section.evolution.map(|e| e.url_base),
            Some("https://evo.example.test".to_owned())
        );
    }

    #[test]
    fn data_models_and_ui_locale_use_defaults_then_file_values() {
        let defaults = load(None, &Environment::new()).expect("loads");
        assert_eq!(defaults.data.models, None);
        assert_eq!(defaults.models(), PathBuf::from("data/models"));
        assert_eq!(defaults.ui.default_locale, "");

        let path = file("[data]\nmodels = \"file-models\"\n\n[ui]\ndefault_locale = \"en-US\"\n");
        let from_file = load(Some(&path), &Environment::new()).expect("loads");
        assert_eq!(from_file.data.models, Some(PathBuf::from("file-models")));
        assert_eq!(from_file.models(), PathBuf::from("file-models"));
        assert_eq!(from_file.ui.default_locale, "en-US");
    }

    #[test]
    fn environment_overrides_data_models_evolution_and_ui_locale() {
        let path = file(
            "[data]\nmodels = \"file-models\"\n\n[evolution]\nurl_base = \"https://file.example.test\"\nwebhook_base_url = \"https://hook-file.example.test\"\ninbound = \"webhook\"\n\n[ui]\ndefault_locale = \"en-US\"\n",
        );
        let environment = env(&[
            ("POPH_DATA_MODELS", "env-models"),
            ("POPH_EVOLUTION_URL_BASE", "https://env.example.test"),
            (
                "POPH_EVOLUTION_WEBHOOK_BASE_URL",
                "https://hook-env.example.test",
            ),
            ("POPH_EVOLUTION_INBOUND", "websocket"),
            ("POPH_UI_DEFAULT_LOCALE", "pt-BR"),
        ]);
        let cfg = load(Some(&path), &environment).expect("loads");

        assert_eq!(cfg.data.models, Some(PathBuf::from("env-models")));
        let evolution = cfg.evolution.expect("evolution from the environment");
        assert_eq!(evolution.url_base, "https://env.example.test");
        assert_eq!(
            evolution.webhook_base_url,
            Some("https://hook-env.example.test".to_owned())
        );
        assert_eq!(
            evolution.inbound,
            poph_types::config::EvolutionInbound::Websocket
        );
        assert_eq!(cfg.ui.default_locale, "pt-BR");
    }

    #[test]
    fn evolution_url_base_from_environment_creates_the_section() {
        let cfg = load(
            None,
            &env(&[("POPH_EVOLUTION_URL_BASE", "https://env.example.test")]),
        )
        .expect("loads");
        let evolution = cfg.evolution.expect("the variable creates the section");
        assert_eq!(evolution.url_base, "https://env.example.test");
        assert_eq!(evolution.webhook_base_url, None);
        assert_eq!(
            evolution.inbound,
            poph_types::config::EvolutionInbound::Webhook
        );
    }

    #[test]
    fn empty_evolution_variables_do_not_create_a_section() {
        for environment in [
            env(&[("POPH_EVOLUTION_URL_BASE", "")]),
            env(&[("POPH_EVOLUTION_WEBHOOK_BASE_URL", "  ")]),
            env(&[("POPH_EVOLUTION_INBOUND", "")]),
            env(&[
                ("POPH_EVOLUTION_URL_BASE", ""),
                ("POPH_EVOLUTION_WEBHOOK_BASE_URL", ""),
                ("POPH_EVOLUTION_INBOUND", " "),
            ]),
        ] {
            let cfg = load(None, &environment).expect("loads");
            assert!(cfg.evolution.is_none());
        }

        let path = file("[data]\nmodels = \"file-models\"\n\n[ui]\ndefault_locale = \"en-US\"\n");
        let cfg = load(
            Some(&path),
            &env(&[("POPH_DATA_MODELS", " "), ("POPH_UI_DEFAULT_LOCALE", "")]),
        )
        .expect("loads");
        assert_eq!(cfg.data.models, Some(PathBuf::from("file-models")));
        assert_eq!(cfg.ui.default_locale, "en-US");
    }

    #[test]
    fn evolution_webhook_or_inbound_without_url_base_is_refused_naming_the_variable() {
        for (variable, key) in [
            (
                "POPH_EVOLUTION_WEBHOOK_BASE_URL",
                "evolution.webhook_base_url",
            ),
            ("POPH_EVOLUTION_INBOUND", "evolution.inbound"),
        ] {
            let value = if variable == "POPH_EVOLUTION_INBOUND" {
                "websocket"
            } else {
                "https://hook.example.test"
            };
            match load(None, &env(&[(variable, value)])) {
                Err(ConfigError::Key {
                    origin, key: named, ..
                }) => {
                    assert_eq!(origin, variable);
                    assert_eq!(named, key);
                }
                other => panic!("expected key error for {variable}, got {other:?}"),
            }
        }
    }

    #[test]
    fn invalid_evolution_and_locale_values_are_refused_naming_the_field() {
        match load(None, &env(&[("POPH_UI_DEFAULT_LOCALE", "fr-FR")])) {
            Err(ConfigError::Validation(DomainError::Validation { field, .. })) => {
                assert_eq!(field, "ui.default_locale")
            }
            other => panic!("expected validation error, got {other:?}"),
        }

        match load(
            None,
            &env(&[("POPH_EVOLUTION_URL_BASE", "ftp://env.example.test")]),
        ) {
            Err(ConfigError::Validation(DomainError::Validation { field, .. })) => {
                assert_eq!(field, "evolution.url_base")
            }
            other => panic!("expected validation error, got {other:?}"),
        }

        match load(
            None,
            &env(&[
                ("POPH_EVOLUTION_URL_BASE", "https://env.example.test"),
                ("POPH_EVOLUTION_WEBHOOK_BASE_URL", "not a url"),
            ]),
        ) {
            Err(ConfigError::Validation(DomainError::Validation { field, .. })) => {
                assert_eq!(field, "evolution.webhook_base_url")
            }
            other => panic!("expected validation error, got {other:?}"),
        }

        match load(
            None,
            &env(&[
                ("POPH_EVOLUTION_URL_BASE", "https://env.example.test"),
                ("POPH_EVOLUTION_INBOUND", "carrier-pigeon"),
            ]),
        ) {
            Err(ConfigError::Key { origin, key, .. }) => {
                assert_eq!(origin, "POPH_EVOLUTION_INBOUND");
                assert_eq!(key, "evolution.inbound");
            }
            other => panic!("expected key error, got {other:?}"),
        }
    }

    #[test]
    fn omitted_llm_fields_use_defaults() {
        let path = file(
            "[llm]\nprovider = \"openai_compativel\"\nurl_base = \"https://api.example.test/v1\"\nmodel = \"example-model\"\n",
        );
        let cfg = load(Some(&path), &Environment::new()).expect("carrega");
        assert_eq!(cfg.llm.provider, "openai_compativel");
        assert_eq!(cfg.llm.api_key_env, VAR_LLM_KEY_DEFAULT);
        assert!(cfg.llm.refuse_model_turn);
        let key = llm_key(&env(&[("OTHER_KEY", "test-value")]), &cfg.llm.api_key_env);
        assert!(key.is_none(), "the key comes from the configured name");
    }

    #[test]
    fn explicit_llm_blocks_keep_every_file_value() {
        let cases = [
            (
                "openrouter",
                "[llm]\nprovider = \"openai_compativel\"\nurl_base = \"https://openrouter.ai/api/v1\"\nkey_env = \"OPENROUTER_API_KEY\"\nmodel = \"example/model-1\"\n",
                poph_types::LlmConfig {
                    provider: "openai_compativel".to_owned(),
                    url_base: "https://openrouter.ai/api/v1".to_owned(),
                    api_key_env: "OPENROUTER_API_KEY".to_owned(),
                    model: "example/model-1".to_owned(),
                    ..poph_types::LlmConfig::default()
                },
            ),
            (
                "desktop",
                "[llm]\nprovider = \"openai_compativel\"\nurl_base = \"https://llm.example.test/v1\"\nkey_env = \"POPH_DESKTOP_LLM_KEY\"\nmodel = \"example-desktop-model\"\n",
                poph_types::LlmConfig {
                    provider: "openai_compativel".to_owned(),
                    url_base: "https://llm.example.test/v1".to_owned(),
                    api_key_env: "POPH_DESKTOP_LLM_KEY".to_owned(),
                    model: "example-desktop-model".to_owned(),
                    ..poph_types::LlmConfig::default()
                },
            ),
            (
                "legacy",
                "[llm]\nprovider = \"antigravity2api\"\nurl_base = \"http://127.0.0.1:8045/v1\"\nkey_env = \"ANTIGRAVITY_API_KEY\"\nmodel = \"example-model\"\n",
                poph_types::LlmConfig {
                    provider: "antigravity2api".to_owned(),
                    url_base: "http://127.0.0.1:8045/v1".to_owned(),
                    api_key_env: "ANTIGRAVITY_API_KEY".to_owned(),
                    model: "example-model".to_owned(),
                    ..poph_types::LlmConfig::default()
                },
            ),
        ];
        for (label, content, expected) in cases {
            let path = file(content);
            let cfg = load(Some(&path), &Environment::new())
                .unwrap_or_else(|error| panic!("{label}: {error}"));
            assert_eq!(cfg.llm, expected, "{label}");
        }
    }

    #[test]
    fn file_without_llm_uses_unconfigured_defaults() {
        let path = file("[server]\nport = 7490\n");
        let cfg = load(Some(&path), &Environment::new()).expect("carrega");
        assert_eq!(cfg.llm.provider, "openai_compativel");
        assert_eq!(cfg.llm.url_base, "");
        assert_eq!(cfg.llm.api_key_env, "LLM_API_KEY");
        assert_eq!(cfg.llm.model, "");
        assert!(!cfg.llm.endpoint_configured());
    }

    #[test]
    fn auto_close_environment_overrides_the_file() {
        let path = file("[auto_close]\nenabled = true\ninterval_minutes = 30\n");
        let environment = env(&[
            ("POPH_AUTO_CLOSE_ENABLED", "false"),
            ("POPH_AUTO_CLOSE_INTERVAL_MINUTES", "45"),
            ("POPH_AUTO_CLOSE_MAX_PER_CYCLE", "900"),
        ]);
        let cfg = load(Some(&path), &environment).expect("loads");
        assert!(!cfg.auto_close.enabled);
        assert_eq!(cfg.auto_close.interval_minutes, 45);
        assert_eq!(cfg.auto_close.inactivity_minutes, 60);
        assert_eq!(cfg.auto_close.max_per_cycle, 900);
        assert_eq!(cfg.auto_close.channels, ["whatsapp"]);
    }

    #[test]
    fn auto_close_empty_environment_does_not_override_the_file() {
        let path = file("[auto_close]\ninterval_minutes = 30\n");
        let cfg = load(
            Some(&path),
            &env(&[("POPH_AUTO_CLOSE_INTERVAL_MINUTES", "  ")]),
        )
        .expect("loads");
        assert_eq!(cfg.auto_close.interval_minutes, 30);
    }

    #[test]
    fn auto_close_zero_from_environment_is_refused_naming_the_field() {
        let cases: [(&str, &str); 3] = [
            (
                "POPH_AUTO_CLOSE_INTERVAL_MINUTES",
                "auto_close.interval_minutes",
            ),
            (
                "POPH_AUTO_CLOSE_INACTIVITY_MINUTES",
                "auto_close.inactivity_minutes",
            ),
            ("POPH_AUTO_CLOSE_MAX_PER_CYCLE", "auto_close.max_per_cycle"),
        ];
        for (variable, field) in cases {
            match load(None, &env(&[(variable, "0")])) {
                Err(ConfigError::Validation(DomainError::Validation { field: named, .. })) => {
                    assert_eq!(named, field)
                }
                other => panic!("expected validation error for {variable}, got {other:?}"),
            }
        }
    }

    #[test]
    fn auto_close_excluded_channel_in_file_is_refused_naming_the_field() {
        let path = file("[auto_close]\nchannels = [\"site\"]\n");
        match load(Some(&path), &Environment::new()) {
            Err(ConfigError::Validation(DomainError::Validation { field, .. })) => {
                assert_eq!(field, "auto_close.channels")
            }
            other => panic!("expected validation error, got {other:?}"),
        }
    }

    #[test]
    fn auto_close_unknown_key_in_file_is_refused() {
        let path = file("[auto_close]\ninterval = 5\n");
        match load(Some(&path), &Environment::new()) {
            Err(ConfigError::Key { origin, key, .. }) => {
                assert_eq!(origin, path.display().to_string());
                assert_eq!(key, "auto_close.interval");
            }
            other => panic!("expected key error, got {other:?}"),
        }
    }

    #[test]
    fn jev_defaults_to_disabled_and_environment_can_enable_it() {
        let cfg = load(None, &Environment::new()).expect("carrega");
        assert!(!cfg.jev.enabled);
        let enabled = load(None, &env(&[("POPH_JEV_ACTIVE", "true")])).expect("carrega");
        assert!(enabled.jev.enabled);
    }

    #[test]
    fn only_g3_g5_g8_and_g9_are_enabled_by_default() {
        let cfg = load(None, &Environment::new()).expect("carrega");
        assert_eq!(cfg.jev.gates, JevGates::default_value());
        assert!(cfg.jev.gates.g3, "G3 must come enabled by default");
        assert!(cfg.jev.gates.g5, "G5 must come enabled by default");
        assert!(cfg.jev.gates.g8, "G8 must come enabled by default");
        assert!(cfg.jev.gates.g9, "G9 must come enabled by default");
        for (name, enabled) in [
            ("g1", cfg.jev.gates.g1),
            ("g4", cfg.jev.gates.g4),
            ("g6", cfg.jev.gates.g6),
            ("g7", cfg.jev.gates.g7),
        ] {
            assert!(!enabled, "{name} must stay disabled by default");
        }
    }

    #[test]
    fn file_without_gates_keeps_g3_g5_and_g8_enabled() {
        let path = file("[jev]\nactive = true\n");
        let cfg = load(Some(&path), &Environment::new()).expect("carrega");
        assert!(cfg.jev.enabled);
        assert!(cfg.jev.gates.g3 && cfg.jev.gates.g5 && cfg.jev.gates.g8);
        assert!(!cfg.jev.gates.g1 && !cfg.jev.gates.g4);
    }

    #[test]
    fn partial_gates_section_overrides_only_listed_gates() {
        let path = file("[jev]\nactive = true\n\n[jev.gates]\ng1 = true\n");
        let cfg = load(Some(&path), &Environment::new()).expect("carrega");
        assert!(cfg.jev.gates.g1, "what the file enables stays enabled");
        assert!(
            cfg.jev.gates.g3 && cfg.jev.gates.g5 && cfg.jev.gates.g8,
            "G3, G5 and G8 absent stay at the default"
        );
        assert!(!cfg.jev.gates.g4);
    }

    #[test]
    fn file_can_disable_g3_g5_and_g8() {
        let path =
            file("[jev]\nactive = true\n\n[jev.gates]\ng3 = false\ng5 = false\ng8 = false\n");
        let cfg = load(Some(&path), &Environment::new()).expect("carrega");
        assert!(!cfg.jev.gates.g3, "g3 = false in the file disables G3");
        assert!(!cfg.jev.gates.g5, "g5 = false in the file disables G5");
        assert!(!cfg.jev.gates.g8, "g8 = false in the file disables G8");

        assert_eq!(
            cfg.jev.gates,
            JevGates {
                g9: true,
                ..JevGates::default()
            }
        );
    }

    #[test]
    fn file_resolution_prefers_flag_then_environment_then_current_dir() {
        let directory = temp_dir();
        let empty = Environment::new();
        assert_eq!(resolve_file(None, &empty, &directory), None);
        fs::write(directory.join(DEFAULT_FILE), "").expect("writes");
        assert_eq!(
            resolve_file(None, &empty, &directory),
            Some(directory.join(DEFAULT_FILE))
        );
        let from_environment = env(&[(VAR_CONFIG, "/tmp/other.toml")]);
        assert_eq!(
            resolve_file(None, &from_environment, &directory),
            Some(PathBuf::from("/tmp/other.toml"))
        );
        assert_eq!(
            resolve_file(
                Some(Path::new("/tmp/flag.toml")),
                &from_environment,
                &directory
            ),
            Some(PathBuf::from("/tmp/flag.toml"))
        );
    }

    #[test]
    fn secrets_come_from_environment_and_empty_values_are_absent() {
        let environment = env(&[(VAR_CIPHER, "test-cipher-secret")]);
        let s = secrets(&environment);
        assert!(s.cipher.is_some());
        assert!(s.typesafe.is_none());
        assert!(!format!("{s:?}").contains("test-cipher-secret"));
    }

    #[test]
    fn llm_key_uses_configured_variable_name() {
        let environment = env(&[
            (VAR_LLM_KEY_DEFAULT, "default-key"),
            ("MY_LLM_KEY", "own-key"),
        ]);
        let default_path = llm_key(&environment, VAR_LLM_KEY_DEFAULT).expect("default key");
        assert_eq!(default_path.expose(), "default-key");
        let custom_key = llm_key(&environment, "MY_LLM_KEY").expect("own key");
        assert_eq!(custom_key.expose(), "own-key");
        assert!(llm_key(&environment, "OTHER_KEY").is_none());
        assert!(llm_key(&environment, VAR_LLM_KEY_DEFAULT).is_some_and(|c| !c.expose().is_empty()));
    }

    #[test]
    fn flows_use_defaults_without_file_or_environment() {
        let cfg = load(None, &Environment::new()).expect("carrega");
        assert_eq!(cfg.flows, poph_types::FlowsConfig::default());
    }

    fn flow_value(flows: &poph_types::FlowsConfig, key: &str) -> u64 {
        match key {
            "max_flows_per_org" => u64::from(flows.max_flows_per_org),
            "max_source_bytes" => flows.max_source_bytes,
            "max_nodes" => u64::from(flows.max_nodes),
            "max_data_bytes" => flows.max_data_bytes,
            "max_rule_ticks" => flows.max_rule_ticks,
            "max_rule_heap" => flows.max_rule_heap,
            "max_decision_jumps" => u64::from(flows.max_decision_hops),
            "revision_cache_mb" => u64::from(flows.revision_cache_mb),
            other => panic!("key without a reader in the test: {other}"),
        }
    }

    #[test]
    fn environment_overrides_every_numeric_flow_key() {
        let cases = [
            (
                "POPH_FLOWS_MAX_FLOWS_PER_ORG",
                "max_flows_per_org",
                "50",
                "200",
            ),
            (
                "POPH_FLOWS_MAX_SOURCE_BYTES",
                "max_source_bytes",
                "2048",
                "4096",
            ),
            ("POPH_FLOWS_MAX_NODES", "max_nodes", "20", "30"),
            (
                "POPH_FLOWS_MAX_DATA_BYTES",
                "max_data_bytes",
                "2048",
                "4096",
            ),
            ("POPH_FLOWS_MAX_TICKS_RULE", "max_rule_ticks", "500", "600"),
            (
                "POPH_FLOWS_MAX_HEAP_RULE",
                "max_rule_heap",
                "131072",
                "262144",
            ),
            (
                "POPH_FLOWS_MAX_DECISION_JUMPS",
                "max_decision_jumps",
                "4",
                "5",
            ),
            (
                "POPH_FLOWS_CACHE_REVISIONS_MB",
                "revision_cache_mb",
                "8",
                "32",
            ),
        ];
        for (variable, key, file_value, environment_value) in cases {
            let path = file(&format!("[flows]\n{key} = {file_value}\n"));
            let file_only = load(Some(&path), &Environment::new()).expect("carrega");
            assert_eq!(
                flow_value(&file_only.flows, key),
                file_value.parse::<u64>().unwrap(),
                "{key} comes from the file"
            );
            let overridden =
                load(Some(&path), &env(&[(variable, environment_value)])).expect("carrega");
            assert_eq!(
                flow_value(&overridden.flows, key),
                environment_value.parse::<u64>().unwrap(),
                "{variable} wins over the file"
            );
        }
    }

    #[test]
    fn flow_enabled_environment_override_accepts_only_true_or_false() {
        let path = file("[flows]\nactive = true\n");
        let disabled = load(Some(&path), &env(&[("POPH_FLOWS_ACTIVE", "false")])).expect("carrega");
        assert!(!disabled.flows.enabled);
        match load(None, &env(&[("POPH_FLOWS_ACTIVE", "yes")])) {
            Err(ConfigError::Environment { variable, .. }) => {
                assert_eq!(variable, "POPH_FLOWS_ACTIVE")
            }
            other => panic!("expected variable error, got {other:?}"),
        }
    }

    #[test]
    fn nonnumeric_environment_flow_value_reports_variable() {
        match load(None, &env(&[("POPH_FLOWS_MAX_NODES", "abc")])) {
            Err(ConfigError::Environment { variable, .. }) => {
                assert_eq!(variable, "POPH_FLOWS_MAX_NODES")
            }
            other => panic!("expected variable error, got {other:?}"),
        }
    }

    #[test]
    fn negative_environment_flow_value_reports_key_and_variable() {
        match load(None, &env(&[("POPH_FLOWS_MAX_NODES", "-1")])) {
            Err(ConfigError::Key { origin, key, .. }) => {
                assert_eq!(origin, "POPH_FLOWS_MAX_NODES");
                assert_eq!(key, "flows.max_nodes");
            }
            other => panic!("expected key error, got {other:?}"),
        }
    }

    #[test]
    fn out_of_range_environment_flow_value_reports_key() {
        match load(None, &env(&[("POPH_FLOWS_MAX_NODES", "61")])) {
            Err(ConfigError::Validation(DomainError::Validation { field, .. })) => {
                assert_eq!(field, "flows.max_nodes")
            }
            other => panic!("expected validation error, got {other:?}"),
        }
    }

    #[test]
    fn out_of_range_file_flow_value_reports_key() {
        let path = file("[flows]\nmax_decision_jumps = 0\n");
        match load(Some(&path), &Environment::new()) {
            Err(ConfigError::Validation(DomainError::Validation { field, .. })) => {
                assert_eq!(field, "flows.max_decision_jumps")
            }
            other => panic!("expected validation error, got {other:?}"),
        }
    }

    #[test]
    fn invalid_file_flow_value_type_reports_key() {
        let path = file("[flows]\nrevision_cache_mb = \"much\"\n");
        match load(Some(&path), &Environment::new()) {
            Err(ConfigError::Key { key, .. }) => assert_eq!(key, "flows.revision_cache_mb"),
            other => panic!("expected key error, got {other:?}"),
        }
    }

    #[test]
    fn mcp_defaults_and_environment_overrides() {
        let defaults = load(None, &Environment::new()).expect("loads");
        assert!(defaults.mcp.enabled);
        assert_eq!(defaults.mcp.public_base_url, "");
        assert!(defaults.mcp.allowed_origins.is_empty());
        assert_eq!(defaults.mcp.rate_limit_per_minute, 120);
        assert_eq!(defaults.mcp.write_rate_limit_per_minute, 30);
        assert_eq!(defaults.mcp.max_result_chars, 24_000);
        assert_eq!(defaults.mcp.max_inline_bytes, 1_048_576);
        assert_eq!(defaults.mcp.max_upload_bytes, 10_485_760);

        let path = file("[mcp]\nenabled = true\nrate_limit_per_minute = 10\n");
        let environment = env(&[
            ("POPH_MCP_ENABLED", "false"),
            ("POPH_MCP_PUBLIC_BASE_URL", "https://mcp.example.test"),
            ("POPH_MCP_RATE_LIMIT_PER_MINUTE", "50"),
            ("POPH_MCP_WRITE_RATE_LIMIT_PER_MINUTE", "12"),
            ("POPH_MCP_MAX_RESULT_CHARS", "8000"),
            ("POPH_MCP_MAX_INLINE_BYTES", "2048"),
            ("POPH_MCP_MAX_UPLOAD_BYTES", "4096"),
        ]);
        let cfg = load(Some(&path), &environment).expect("loads");
        assert!(!cfg.mcp.enabled);
        assert_eq!(cfg.mcp.public_base_url, "https://mcp.example.test");
        assert_eq!(cfg.mcp.rate_limit_per_minute, 50);
        assert_eq!(cfg.mcp.write_rate_limit_per_minute, 12);
        assert_eq!(cfg.mcp.max_result_chars, 8000);
        assert_eq!(cfg.mcp.max_inline_bytes, 2048);
        assert_eq!(cfg.mcp.max_upload_bytes, 4096);

        match load(None, &env(&[("POPH_MCP_ENABLED", "yes")])) {
            Err(ConfigError::Environment { variable, .. }) => {
                assert_eq!(variable, "POPH_MCP_ENABLED")
            }
            other => panic!("expected variable error, got {other:?}"),
        }
    }

    #[test]
    fn file_can_disable_flow_engine_and_g9() {
        let path = file("[flows]\nactive = false\n\n[jev.gates]\ng9 = false\n");
        let cfg = load(Some(&path), &Environment::new()).expect("carrega");
        assert!(!cfg.flows.enabled);
        assert!(!cfg.jev.gates.g9);
    }

    #[test]
    fn update_check_environment_and_file() {
        let defaults = load(None, &Environment::new()).expect("loads");
        assert!(defaults.update_check_enabled());

        let disabled = load(None, &env(&[("POPH_UPDATE_CHECK", "false")])).expect("loads");
        assert_eq!(disabled.update_check.enabled, Some(false));
        assert!(!disabled.update_check_enabled());

        let enabled = load(None, &env(&[("POPH_UPDATE_CHECK", "true")])).expect("loads");
        assert_eq!(enabled.update_check.enabled, Some(true));
        assert!(enabled.update_check_enabled());

        let path = file("[update_check]\nenabled = false\n");
        let from_file = load(Some(&path), &Environment::new()).expect("loads");
        assert!(!from_file.update_check_enabled());

        let from_env = load(Some(&path), &env(&[("POPH_UPDATE_CHECK", "true")])).expect("loads");
        assert!(from_env.update_check_enabled());

        match load(None, &env(&[("POPH_UPDATE_CHECK", "yes")])) {
            Err(ConfigError::Environment { variable, .. }) => {
                assert_eq!(variable, "POPH_UPDATE_CHECK")
            }
            other => panic!("expected variable error, got {other:?}"),
        }
    }
}
