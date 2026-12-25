use std::fs::{self, File};
use std::path::Path;
use std::time::Duration;

use poph_evolution::{DisconnectReason, EventSocket, SocketError, SocketEvent, SocketOptions};
use poph_server::media_download::{MIN_FREE_DISK_BYTES, available_disk_bytes};
use poph_types::config::EvolutionInbound;
use poph_types::{HarnessConfig, Secret};
use serde::Serialize;
use tracing::debug;

use crate::config::{
    self, ConfigError, Secrets, VAR_CIPHER, VAR_EVOLUTION, VAR_LLM_KEY_DEFAULT, VAR_TYPESAFE,
};

pub const REPORT_VERSION: u32 = 1;

const SOCKET_CHECK_NAME: &str = "Evolution event socket";
const SOCKET_PROBE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Ok,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub name: String,
    pub level: Level,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Binary {
    pub name: &'static str,
    pub version: &'static str,
    pub rustc: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    pub report_version: u32,
    pub status: &'static str,
    pub binary: Binary,
    pub checks: Vec<Check>,
}

#[derive(Debug, Clone, Copy)]
pub struct Input<'a> {
    pub config: Result<&'a HarnessConfig, &'a ConfigError>,
    pub file: Option<&'a Path>,
    pub secrets: &'a Secrets,
    pub llm_key: Option<&'a Secret>,
    pub environment: Option<&'a crate::config::Environment>,
    pub agents_by_provider: Option<&'a [(String, u64)]>,
}

pub fn generate(input: Input<'_>) -> Report {
    let mut checks = vec![binary_check(), file_check(input.file)];

    match input.config {
        Err(error) => checks.push(Check {
            name: "configuration".to_owned(),
            level: Level::Error,
            detail: error.to_string(),
        }),
        Ok(config) => {
            checks.push(Check {
                name: "configuration".to_owned(),
                level: Level::Ok,
                detail: "valid values".to_owned(),
            });
            checks.push(data_folder(&config.data.directory));
            if let Some(first_token) = first_admin_token_check(&config.data.directory) {
                checks.push(first_token);
            }
            checks.push(media_disk_check(&config.blobs()));
            checks.push(database_check("harness.db", &config.harness_db()));
            checks.push(database_check("rag.db", &config.rag_db()));
            checks.extend(flow_checks(&config.flows));
            checks.push(mcp_check(&config.mcp));
            checks.push(transcription_check(
                config.transcription.as_ref(),
                input.environment,
            ));
            checks.extend(provider_checks(config, input));
            if let Some(evolution) = &config.evolution
                && evolution.inbound == EvolutionInbound::Websocket
            {
                checks.push(evolution_socket_check_blocking(
                    &evolution.url_base,
                    input.secrets.evolution.clone(),
                    SOCKET_PROBE_TIMEOUT,
                ));
            }
        }
    }

    let jev_enabled = matches!(input.config, Ok(config) if config.jev.enabled);
    let evolution_configured = matches!(input.config, Ok(config) if config.evolution.is_some());

    let cipher_set = input.secrets.cipher.is_some();
    match input.config {
        Ok(config) => checks.push(cipher_check(cipher_set, &config.data.directory)),
        Err(_) => checks.push(required_variable(VAR_CIPHER, cipher_set)),
    }
    match input.config {
        Ok(config) => checks.push(llm_check(&config.llm, input.llm_key.is_some())),
        Err(_) => checks.push(required_variable(
            VAR_LLM_KEY_DEFAULT,
            input.llm_key.is_some(),
        )),
    }
    if jev_enabled {
        checks.push(required_variable(
            VAR_TYPESAFE,
            input.secrets.typesafe.is_some(),
        ));
    }
    if evolution_configured {
        checks.push(required_variable(
            VAR_EVOLUTION,
            input.secrets.evolution.is_some(),
        ));
    }

    for check in &checks {
        debug!("check" = %check.name, level = ?check.level, "doctor check");
    }

    let has_error = checks.iter().any(|v| v.level == Level::Error);
    Report {
        report_version: REPORT_VERSION,
        status: if has_error { "error" } else { "ok" },
        binary: Binary {
            name: env!("CARGO_PKG_NAME"),
            version: env!("CARGO_PKG_VERSION"),
            rustc: env!("POPH_RUSTC_VERSION"),
        },
        checks,
    }
}

impl Report {
    pub fn has_error(&self) -> bool {
        self.status == "error"
    }

    pub fn text(&self) -> String {
        let mut output = String::from("POP Harness: environment diagnosis\n\n");
        for check in &self.checks {
            let mark = match check.level {
                Level::Ok => "[ok]     ",
                Level::Warning => "[warning]",
                Level::Error => "[error]  ",
            };
            output.push_str(&format!("{mark} {}: {}\n", check.name, check.detail));
        }
        let errors = self
            .checks
            .iter()
            .filter(|v| v.level == Level::Error)
            .count();
        let warnings = self
            .checks
            .iter()
            .filter(|v| v.level == Level::Warning)
            .count();
        output.push('\n');
        if errors == 0 {
            output.push_str(&format!("Environment ready ({warnings} warning(s)).\n"));
        } else {
            output.push_str(&format!(
                "{errors} error(s) to fix ({warnings} warning(s)).\n"
            ));
        }
        output
    }

    pub fn json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|error| {
            format!("{{\"report_version\":{REPORT_VERSION},\"status\":\"erro\",\"detalhe\":\"{error}\"}}")
        })
    }
}

fn binary_check() -> Check {
    Check {
        name: "binary and toolchain".to_owned(),
        level: Level::Ok,
        detail: format!(
            "poph {}, compiled with {}",
            env!("CARGO_PKG_VERSION"),
            env!("POPH_RUSTC_VERSION")
        ),
    }
}

fn file_check(file: Option<&Path>) -> Check {
    let (level, detail) = match file {
        None => (
            Level::Ok,
            "no file given; using defaults and environment".to_owned(),
        ),
        Some(path) if path.is_file() => (Level::Ok, format!("read from {}", path.display())),
        Some(path) => (Level::Error, format!("{} not found", path.display())),
    };
    Check {
        name: "configuration file".to_owned(),
        level,
        detail,
    }
}

fn provider_checks(config: &HarnessConfig, input: Input<'_>) -> Vec<Check> {
    let mut checks = Vec::new();
    for (name, sobreposicao) in &config.providers {
        let efetivo = sobreposicao.effective(&config.llm);
        let key = match input.environment {
            Some(environment) => config::llm_key(environment, &efetivo.api_key_env),
            None => None,
        };
        let (level, key_text) = match (input.environment, key.is_some()) {
            (None, _) => (Level::Ok, String::new()),
            (Some(_), true) => (Level::Ok, format!("key {} set", efetivo.api_key_env)),
            (Some(_), false) => (
                Level::Warning,
                format!("key {} missing from the environment", efetivo.api_key_env),
            ),
        };
        let suffix = if key_text.is_empty() {
            String::new()
        } else {
            format!(" · {key_text}")
        };
        checks.push(Check {
            name: format!("provider {name}"),
            level,
            detail: format!(
                "{} · {} concurrent calls{suffix}",
                efetivo.url_base, efetivo.concurrent_calls
            ),
        });
    }
    let Some(count) = input.agents_by_provider else {
        return checks;
    };
    let mut orphans = Vec::new();
    for (choice, total) in count {
        if *total == 0
            || HarnessConfig::provider_is_default(choice)
            || config.providers.contains_key(choice.trim())
        {
            continue;
        }
        orphans.push(format!("{choice} ({total})"));
    }
    if !orphans.is_empty() {
        checks.push(Check {
            name: "agents provider".to_owned(),
            level: Level::Warning,
            detail: format!(
                "{} agent(s) point to a nonexistent provider: {}",
                orphans.len(),
                orphans.join(", ")
            ),
        });
    }
    checks
}

fn first_admin_token_check(directory: &Path) -> Option<Check> {
    let path = crate::managed::first_token_path(directory);
    if !path.exists() {
        return None;
    }
    Some(Check {
        name: "first admin token".to_owned(),
        level: Level::Warning,
        detail: format!(
            "{} still exists: read it with `cat {}` and remove the file after storing the token",
            path.display(),
            path.display()
        ),
    })
}

fn cipher_check(from_environment: bool, directory: &Path) -> Check {
    if from_environment {
        return required_variable(VAR_CIPHER, true);
    }
    let path = crate::managed::cipher_key_path(directory);
    let present = fs::read_to_string(&path)
        .map(|text| !text.trim().is_empty())
        .unwrap_or(false);
    if present {
        return Check {
            name: format!("variable {VAR_CIPHER}"),
            level: Level::Ok,
            detail: format!("set in {} (value not shown)", path.display()),
        };
    }
    required_variable(VAR_CIPHER, false)
}

fn data_folder(directory: &Path) -> Check {
    let path = std::path::absolute(directory).unwrap_or_else(|_| directory.to_path_buf());
    let (level, detail) = if path.is_dir() {
        if gravavel(&path) {
            (
                Level::Ok,
                format!("{} exists and accepts writes", path.display()),
            )
        } else {
            (
                Level::Error,
                format!("{} exists, but does not accept writes", path.display()),
            )
        }
    } else if path.exists() {
        (
            Level::Error,
            format!("{} exists and is not a folder", path.display()),
        )
    } else {
        match path.ancestors().skip(1).find(|parent| parent.is_dir()) {
            Some(parent) if gravavel(parent) => (
                Level::Ok,
                format!(
                    "{} does not exist yet; it will be created (the folder above accepts writes)",
                    path.display()
                ),
            ),
            Some(parent) => (
                Level::Error,
                format!(
                    "{} does not exist and {} does not accept writes",
                    path.display(),
                    parent.display()
                ),
            ),
            None => (
                Level::Error,
                format!("{} has no existing parent folder", path.display()),
            ),
        }
    };
    Check {
        name: "data folder".to_owned(),
        level,
        detail,
    }
}

fn media_disk_check(blobs: &Path) -> Check {
    media_disk_check_with(blobs, available_disk_bytes(blobs))
}

fn media_disk_check_with(blobs: &Path, available: Option<u64>) -> Check {
    let path = std::path::absolute(blobs).unwrap_or_else(|_| blobs.to_path_buf());
    match available {
        Some(bytes) if bytes < MIN_FREE_DISK_BYTES => Check {
            name: "media disk".to_owned(),
            level: Level::Warning,
            detail: format!(
                "below 10 GiB available at {}; media files above 20 MiB wait for space",
                path.display()
            ),
        },
        Some(_) => Check {
            name: "media disk".to_owned(),
            level: Level::Ok,
            detail: format!("at least 10 GiB available at {}", path.display()),
        },
        None => Check {
            name: "media disk".to_owned(),
            level: Level::Ok,
            detail: format!("free space unknown at {}", path.display()),
        },
    }
}

fn gravavel(folder: &Path) -> bool {
    let test_file = folder.join(format!(".poph-doctor-{}.tmp", std::process::id()));
    let ok = File::create(&test_file).is_ok();
    let _ = fs::remove_file(&test_file);
    ok
}

fn database_check(name: &str, path: &Path) -> Check {
    let name = format!("database {name}");
    let (level, detail) = if !path.exists() {
        (
            Level::Warning,
            format!(
                "{} does not exist yet; create it with `poph migrate`",
                path.display()
            ),
        )
    } else if path.is_dir() {
        (
            Level::Error,
            format!("{} is a folder, not a database", path.display()),
        )
    } else {
        match poph_store::file_version(path) {
            Ok(Some(version)) => (
                Level::Ok,
                format!("SQLite format, schema version {version}"),
            ),
            Ok(None) => (
                Level::Warning,
                format!(
                    "{} exists, but has not been migrated yet; run `poph migrate`",
                    path.display()
                ),
            ),
            Err(reason) => (
                Level::Error,
                format!(
                    "{} is not a valid SQLite database: {reason}",
                    path.display()
                ),
            ),
        }
    };
    Check {
        name,
        level,
        detail,
    }
}

fn flow_checks(flows: &poph_types::FlowsConfig) -> Vec<Check> {
    let (level, detail) = if flows.enabled {
        (Level::Ok, "yes: the flow engine runs".to_owned())
    } else {
        (
            Level::Warning,
            "no: the flow engine is disabled; the Cases are still created".to_owned(),
        )
    };
    vec![
        Check {
            name: "flows.active".to_owned(),
            level,
            detail,
        },
        Check {
            name: "flows.caps".to_owned(),
            level: Level::Ok,
            detail: format!(
                "flows per org {}; script {} bytes; nodes {}; data {} bytes; rule steps {}; \
                 rule memory {} bytes; decision hops {}; revision cache {} MB",
                flows.max_flows_per_org,
                flows.max_source_bytes,
                flows.max_nodes,
                flows.max_data_bytes,
                flows.max_rule_ticks,
                flows.max_rule_heap,
                flows.max_decision_hops,
                flows.revision_cache_mb,
            ),
        },
    ]
}

fn mcp_check(mcp: &poph_types::McpConfig) -> Check {
    let (level, detail) = if mcp.enabled {
        (
            Level::Ok,
            "enabled: POST /mcp is mounted and requires authentication (per-org settings apply)"
                .to_owned(),
        )
    } else {
        (
            Level::Ok,
            "disabled: POST /mcp is not served; protected resource metadata stays available"
                .to_owned(),
        )
    };
    Check {
        name: "mcp".to_owned(),
        level,
        detail,
    }
}

fn transcription_check(
    transcription: Option<&poph_types::config::TranscriptionConfig>,
    environment: Option<&crate::config::Environment>,
) -> Check {
    let Some(transcription) = transcription else {
        return Check {
            name: "transcription".to_owned(),
            level: Level::Warning,
            detail: "off: no [transcription] section".to_owned(),
        };
    };
    let key_set = environment
        .and_then(|environment| crate::config::llm_key(environment, &transcription.key_env))
        .is_some();
    if key_set {
        Check {
            name: "transcription".to_owned(),
            level: Level::Ok,
            detail: format!(
                "configured: {} · model {} · key {} set",
                transcription.url_base, transcription.model, transcription.key_env
            ),
        }
    } else {
        Check {
            name: "transcription".to_owned(),
            level: Level::Warning,
            detail: format!("key {} missing from the environment", transcription.key_env),
        }
    }
}

fn llm_check(llm: &poph_types::LlmConfig, key_set: bool) -> Check {
    let key_state = if key_set { "set" } else { "missing" };
    if !llm.endpoint_configured() {
        return Check {
            name: "llm".to_owned(),
            level: Level::Warning,
            detail: format!(
                "not configured: set url_base and model in [llm] · key {} {key_state}",
                llm.api_key_env
            ),
        };
    }
    Check {
        name: "llm".to_owned(),
        level: if key_set { Level::Ok } else { Level::Warning },
        detail: format!(
            "{} · model {} · key {} {key_state}",
            llm.url_base, llm.model, llm.api_key_env
        ),
    }
}

fn required_variable(name: &str, presente: bool) -> Check {
    let (level, detail) = if presente {
        (Level::Ok, "set (value not shown)".to_owned())
    } else {
        (
            Level::Error,
            format!("missing; set {name} in the environment"),
        )
    };
    Check {
        name: format!("variable {name}"),
        level,
        detail,
    }
}

fn socket_check(level: Level, detail: String) -> Check {
    Check {
        name: SOCKET_CHECK_NAME.to_owned(),
        level,
        detail,
    }
}

async fn evolution_socket_check(url_base: &str, key: Option<Secret>, timeout: Duration) -> Check {
    let Some(key) = key else {
        return socket_check(
            Level::Error,
            format!("auth refused: {VAR_EVOLUTION} is not set"),
        );
    };
    let mut socket = match EventSocket::connect(url_base, key, SocketOptions::default()) {
        Ok(socket) => socket,
        Err(SocketError::InvalidUrl) => {
            return socket_check(
                Level::Error,
                format!("protocol error: invalid Evolution url {url_base}"),
            );
        }
        Err(SocketError::InvalidKey) => {
            return socket_check(
                Level::Error,
                format!("auth refused: {VAR_EVOLUTION} is not usable"),
            );
        }
    };
    let deadline = tokio::time::Instant::now() + timeout;
    let outcome = loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break socket_check(
                Level::Error,
                format!(
                    "unreachable: no connection to {url_base} within {} s",
                    timeout.as_secs_f64()
                ),
            );
        }
        match tokio::time::timeout(remaining, socket.recv()).await {
            Err(_) => {
                break socket_check(
                    Level::Error,
                    format!(
                        "unreachable: no connection to {url_base} within {} s",
                        timeout.as_secs_f64()
                    ),
                );
            }
            Ok(None) => {
                break socket_check(
                    Level::Error,
                    format!("unreachable: {url_base} closed the connection"),
                );
            }
            Ok(Some(SocketEvent::Connected)) => {
                break socket_check(Level::Ok, format!("ok: connected to {url_base}"));
            }
            Ok(Some(SocketEvent::Event { .. })) => continue,
            Ok(Some(SocketEvent::Disconnected { reason })) => {
                let detail = match reason {
                    DisconnectReason::Auth => format!("auth refused: {url_base}"),
                    DisconnectReason::Protocol => {
                        format!("protocol error: {url_base} sent an invalid handshake")
                    }
                    _ => format!("unreachable: {url_base}"),
                };
                break socket_check(Level::Error, detail);
            }
        }
    };
    socket.stop().await;
    outcome
}

fn evolution_socket_check_blocking(
    url_base: &str,
    key: Option<Secret>,
    timeout: Duration,
) -> Check {
    match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime.block_on(evolution_socket_check(url_base, key, timeout)),
        Err(_) => socket_check(
            Level::Error,
            format!("unreachable: could not start the socket probe for {url_base}"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use crate::config::Environment;

    use super::*;

    fn temp_folder(label: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!(
            "poph-doctor-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&folder).expect("creates test folder");
        folder
    }

    fn config_em(folder: &Path) -> HarnessConfig {
        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("data");
        config
    }

    fn full_secrets() -> Secrets {
        crate::config::secrets(&Environment::from([
            (VAR_CIPHER.to_owned(), "SEGREDO-CIFRA-XYZ-1".to_owned()),
            (
                VAR_LLM_KEY_DEFAULT.to_owned(),
                "SEGREDO-LLM-XYZ-2".to_owned(),
            ),
        ]))
    }

    fn llm_key_for_test() -> Secret {
        Secret::new("SEGREDO-LLM-XYZ-2".to_owned())
    }

    fn achar<'a>(report: &'a Report, name: &str) -> &'a Check {
        report
            .checks
            .iter()
            .find(|v| v.name == name)
            .unwrap_or_else(|| panic!("check {name} not found"))
    }

    #[test]
    fn clean_environment_exits_ok_and_creates_nothing_outside_data_folder() {
        let folder = temp_folder("ok");
        let config = config_em(&folder);
        let report = generate(Input {
            config: Ok(&config),
            file: None,
            secrets: &full_secrets(),
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        assert!(!report.has_error(), "{}", report.text());
        assert_eq!(achar(&report, "database harness.db").level, Level::Warning);
        assert_eq!(achar(&report, "database rag.db").level, Level::Warning);
    }

    #[test]
    fn doctor_lists_providers_and_warns_missing_provider() {
        let folder = temp_folder("providers");
        let mut config = config_em(&folder);
        config.providers.insert(
            "openai-strong".to_owned(),
            poph_types::ProviderConfig {
                url_base: Some("https://api.example.com/v1".to_owned()),
                concurrent_calls: Some(4),
                ..poph_types::ProviderConfig::default()
            },
        );
        let environment = Environment::from([
            (VAR_CIPHER.to_owned(), "SEGREDO-CIFRA-XYZ-1".to_owned()),
            (
                VAR_LLM_KEY_DEFAULT.to_owned(),
                "SEGREDO-LLM-XYZ-2".to_owned(),
            ),
        ]);
        let agents = vec![
            ("antigravity2api".to_owned(), 1_u64),
            ("openai-strong".to_owned(), 2_u64),
            ("gone-from-toml".to_owned(), 3_u64),
        ];
        let report = generate(Input {
            config: Ok(&config),
            file: None,
            secrets: &full_secrets(),
            llm_key: Some(&llm_key_for_test()),
            environment: Some(&environment),
            agents_by_provider: Some(&agents),
        });

        let line = achar(&report, "provider openai-strong");
        assert_eq!(line.level, Level::Ok, "{}", line.detail);
        assert!(
            line.detail.contains("https://api.example.com/v1"),
            "{}",
            line.detail
        );
        assert!(
            line.detail.contains("4 concurrent calls"),
            "{}",
            line.detail
        );
        assert!(line.detail.contains(VAR_LLM_KEY_DEFAULT), "{}", line.detail);
        assert!(line.detail.contains("set"), "{}", line.detail);

        let orphans = achar(&report, "agents provider");
        assert_eq!(orphans.level, Level::Warning);
        assert!(
            orphans.detail.contains("gone-from-toml"),
            "{}",
            orphans.detail
        );
        assert!(
            !orphans.detail.contains("openai-strong"),
            "{}",
            orphans.detail
        );
    }

    #[test]
    fn doctor_lists_flows_enabled_and_caps() {
        let folder = temp_folder("flows");
        let config = config_em(&folder);
        let report = generate(Input {
            config: Ok(&config),
            file: None,
            secrets: &full_secrets(),
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        let active = achar(&report, "flows.active");
        assert_eq!(active.level, Level::Ok);
        assert!(active.detail.starts_with("yes"), "{}", active.detail);
        let caps = achar(&report, "flows.caps");
        assert!(
            caps.detail.contains("revision cache 16 MB"),
            "{}",
            caps.detail
        );
        assert!(caps.detail.contains("nodes 60"), "{}", caps.detail);
        assert!(caps.detail.contains("decision hops 10"), "{}", caps.detail);
        assert!(report.text().contains("flows.caps"));
    }

    #[test]
    fn doctor_reports_mcp_enabled_and_disabled() {
        let folder = temp_folder("mcp");
        let config = config_em(&folder);
        let enabled = generate(Input {
            config: Ok(&config),
            file: None,
            secrets: &full_secrets(),
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        let line = achar(&enabled, "mcp");
        assert_eq!(line.level, Level::Ok);
        assert!(line.detail.starts_with("enabled"), "{}", line.detail);
        assert!(enabled.text().contains("mcp: "));
        let mut config = config;
        config.mcp.enabled = false;
        let disabled = generate(Input {
            config: Ok(&config),
            file: None,
            secrets: &full_secrets(),
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        let line = achar(&disabled, "mcp");
        assert_eq!(line.level, Level::Ok);
        assert!(line.detail.starts_with("disabled"), "{}", line.detail);
    }

    #[test]
    fn doctor_warns_flow_engine_disabled_without_error() {
        let folder = temp_folder("flows-off");
        let mut config = config_em(&folder);
        config.flows.enabled = false;
        let report = generate(Input {
            config: Ok(&config),
            file: None,
            secrets: &full_secrets(),
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        let active = achar(&report, "flows.active");
        assert_eq!(active.level, Level::Warning);
        assert!(active.detail.starts_with("no"), "{}", active.detail);
        assert!(!report.has_error(), "{}", report.text());
    }

    #[test]
    fn missing_variable_is_error_naming_it() {
        let folder = temp_folder("no-cipher");
        let config = config_em(&folder);
        let secrets = crate::config::secrets(&Environment::from([(
            VAR_LLM_KEY_DEFAULT.to_owned(),
            "SEGREDO-LLM-XYZ-2".to_owned(),
        )]));
        let report = generate(Input {
            config: Ok(&config),
            file: None,
            secrets: &secrets,
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        assert!(report.has_error());
        let v = achar(&report, "variable POPH_CIPHER_KEY");
        assert_eq!(v.level, Level::Error);
        assert!(v.detail.contains("POPH_CIPHER_KEY"));
    }

    #[test]
    fn llm_key_name_comes_from_config() {
        let folder = temp_folder("llm-key");
        let mut config = config_em(&folder);
        config.llm.api_key_env = "MY_LLM_KEY".to_owned();
        let report = generate(Input {
            config: Ok(&config),
            file: None,
            secrets: &full_secrets(),
            llm_key: None,
            environment: None,
            agents_by_provider: None,
        });
        let v = achar(&report, "llm");
        assert_eq!(v.level, Level::Warning);
        assert!(v.detail.contains("MY_LLM_KEY"), "{}", v.detail);
        assert!(v.detail.contains("missing"), "{}", v.detail);
        assert!(v.detail.contains("not configured"), "{}", v.detail);
        assert!(!report.text().contains("variable MY_LLM_KEY"));
        assert!(!report.has_error(), "{}", report.text());
    }

    #[test]
    fn llm_check_shows_endpoint_model_and_key_state() {
        let folder = temp_folder("llm-check");
        let mut config = config_em(&folder);
        config.llm.url_base = "https://api.example.test/v1".to_owned();
        config.llm.model = "example-model".to_owned();
        let with_key = generate(Input {
            config: Ok(&config),
            file: None,
            secrets: &full_secrets(),
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        let line = achar(&with_key, "llm");
        assert_eq!(line.level, Level::Ok);
        assert_eq!(
            line.detail,
            "https://api.example.test/v1 · model example-model · key LLM_API_KEY set"
        );
        assert!(!with_key.text().contains("SEGREDO-LLM-XYZ-2"));

        let without_key = generate(Input {
            config: Ok(&config),
            file: None,
            secrets: &full_secrets(),
            llm_key: None,
            environment: None,
            agents_by_provider: None,
        });
        let line = achar(&without_key, "llm");
        assert_eq!(line.level, Level::Warning);
        assert!(line.detail.contains("missing"), "{}", line.detail);
        assert!(!without_key.has_error(), "{}", without_key.text());
    }

    #[test]
    fn llm_check_without_endpoint_warns_not_configured() {
        let folder = temp_folder("llm-unconfigured");
        let config = config_em(&folder);
        let keys = [None, Some(llm_key_for_test())];
        for key in &keys {
            let report = generate(Input {
                config: Ok(&config),
                file: None,
                secrets: &full_secrets(),
                llm_key: key.as_ref(),
                environment: None,
                agents_by_provider: None,
            });
            let line = achar(&report, "llm");
            assert_eq!(line.level, Level::Warning);
            assert!(line.detail.contains("not configured"), "{}", line.detail);
            assert!(!report.has_error(), "{}", report.text());
        }
    }

    #[test]
    fn jev_key_required_only_with_jev_enabled() {
        let folder = temp_folder("jev");
        let mut config = config_em(&folder);
        let secrets = full_secrets();
        let disabled = generate(Input {
            config: Ok(&config),
            file: None,
            secrets: &secrets,
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        assert!(
            disabled
                .checks
                .iter()
                .all(|v| v.name != "variable TYPESAFE_API_KEY")
        );
        config.jev.enabled = true;
        let enabled = generate(Input {
            config: Ok(&config),
            file: None,
            secrets: &secrets,
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        assert_eq!(
            achar(&enabled, "variable TYPESAFE_API_KEY").level,
            Level::Error
        );
    }

    #[test]
    fn secret_never_appears_in_text_or_json() {
        let folder = temp_folder("secret");
        let config = config_em(&folder);
        let secrets = full_secrets();
        let report = generate(Input {
            config: Ok(&config),
            file: None,
            secrets: &secrets,
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        let text = report.text();
        let json = report.json();
        for value in ["SEGREDO-CIFRA-XYZ-1", "SEGREDO-LLM-XYZ-2"] {
            assert!(!text.contains(value), "leaked in the text");
            assert!(!json.contains(value), "leaked in the JSON");
        }
    }

    #[test]
    fn json_has_stable_format() {
        let folder = temp_folder("json");
        let config = config_em(&folder);
        let report = generate(Input {
            config: Ok(&config),
            file: None,
            secrets: &full_secrets(),
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        let value: serde_json::Value = serde_json::from_str(&report.json()).expect("valid JSON");
        assert_eq!(value["report_version"], 1);
        assert_eq!(value["status"], "ok");
        assert_eq!(value["binary"]["name"], "poph");
        assert!(value["checks"].is_array());
        let first = &value["checks"][0];
        assert!(first["name"].is_string());
        assert!(["ok", "warning", "error"].contains(&first["level"].as_str().unwrap_or("")));
    }

    #[test]
    fn migrated_database_shows_schema_version() {
        let folder = temp_folder("database");
        let harness = folder.join("harness.db");
        let rag = folder.join("rag.db");
        let store = poph_store::Store::open_at(&harness, &rag).expect("creates the databases");
        drop(store);

        let v = database_check("harness.db", &harness);
        assert_eq!(v.level, Level::Ok, "{}", v.detail);
        let expected = format!("version {}", poph_store::harness_target_version());
        assert!(v.detail.contains(&expected), "{}", v.detail);

        let r = database_check("rag.db", &rag);
        assert_eq!(r.level, Level::Ok, "{}", r.detail);
        assert!(r.detail.contains("version 0"), "{}", r.detail);
    }

    #[test]
    fn unmigrated_database_is_warning() {
        let folder = temp_folder("no-migration");
        let path = folder.join("rag.db");
        fs::write(&path, b"").expect("writes empty file");
        let v = database_check("rag.db", &path);
        assert_eq!(v.level, Level::Warning, "{}", v.detail);
        assert!(v.detail.contains("poph migrate"), "{}", v.detail);
    }

    #[test]
    fn non_sqlite_file_is_error() {
        let folder = temp_folder("junk");
        let path = folder.join("rag.db");
        fs::write(&path, b"this is not a database").expect("writes");
        assert_eq!(database_check("rag.db", &path).level, Level::Error);
    }

    #[test]
    fn data_folder_as_file_is_error() {
        let folder = temp_folder("file-in-place");
        let path = folder.join("data");
        fs::write(&path, b"x").expect("writes");
        assert_eq!(data_folder(&path).level, Level::Error);
    }

    #[test]
    fn config_error_appears_in_report() {
        let error = ConfigError::Key {
            origin: "poph.toml".to_owned(),
            key: "server.portaa".to_owned(),
            reason: "unknown field".to_owned(),
        };
        let report = generate(Input {
            config: Err(&error),
            file: None,
            secrets: &full_secrets(),
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        assert!(report.has_error());
        assert!(report.text().contains("server.portaa"));
    }

    const EVOLUTION_KEY: &str = "SEGREDO-EVOLUTION-XYZ-3";

    #[derive(Clone, Copy)]
    enum FakeMode {
        Connected,
        AuthRefused,
        Protocol,
        Silent,
    }

    async fn start_fake(mode: FakeMode) -> (String, tokio::task::JoinHandle<()>) {
        use axum::Router;
        use axum::extract::State;
        use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
        use axum::response::IntoResponse;
        use axum::routing::get;
        use futures::{SinkExt, StreamExt};

        async fn upgrade(ws: WebSocketUpgrade, State(mode): State<FakeMode>) -> impl IntoResponse {
            ws.on_upgrade(move |socket: WebSocket| async move {
                let (mut sink, mut stream) = socket.split();
                match mode {
                    FakeMode::Silent => {
                        std::future::pending::<()>().await;
                    }
                    FakeMode::Protocol => {
                        let _ = sink.send(WsMessage::Text("0{invalid".into())).await;
                        let _ = stream.next().await;
                    }
                    FakeMode::Connected | FakeMode::AuthRefused => {
                        let _ = sink
                            .send(WsMessage::Text(
                                r#"0{"sid":"fake","pingInterval":25000,"pingTimeout":20000,"maxPayload":1000000}"#
                                    .into(),
                            ))
                            .await;
                        let _ = stream.next().await;
                        let answer = match mode {
                            FakeMode::Connected => r#"40{"sid":"fake"}"#,
                            _ => r#"44{"message":"unauthorized"}"#,
                        };
                        let _ = sink.send(WsMessage::Text(answer.into())).await;
                        let _ = stream.next().await;
                    }
                }
            })
        }

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind fake");
        let addr = listener.local_addr().expect("fake address");
        let app = Router::new()
            .route("/socket.io/", get(upgrade))
            .with_state(mode);
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (format!("http://{addr}"), task)
    }

    async fn closed_port_url() -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind closure");
        let addr = listener.local_addr().expect("closure address");
        drop(listener);
        format!("http://{addr}")
    }

    fn evolution_key() -> Option<Secret> {
        Some(Secret::new(EVOLUTION_KEY.to_owned()))
    }

    #[tokio::test]
    async fn socket_check_ok_when_connected() {
        let (url, task) = start_fake(FakeMode::Connected).await;
        let check = evolution_socket_check(&url, evolution_key(), Duration::from_secs(5)).await;
        task.abort();
        assert_eq!(check.name, SOCKET_CHECK_NAME);
        assert_eq!(check.level, Level::Ok, "{}", check.detail);
        assert!(check.detail.contains("ok"), "{}", check.detail);
        assert!(!check.detail.contains(EVOLUTION_KEY));
    }

    #[tokio::test]
    async fn socket_check_auth_refused_on_44() {
        let (url, task) = start_fake(FakeMode::AuthRefused).await;
        let check = evolution_socket_check(&url, evolution_key(), Duration::from_secs(5)).await;
        task.abort();
        assert_eq!(check.level, Level::Error, "{}", check.detail);
        assert!(check.detail.contains("auth refused"), "{}", check.detail);
        assert!(!check.detail.contains(EVOLUTION_KEY));
    }

    #[tokio::test]
    async fn socket_check_protocol_error_on_bad_open_packet() {
        let (url, task) = start_fake(FakeMode::Protocol).await;
        let check = evolution_socket_check(&url, evolution_key(), Duration::from_secs(5)).await;
        task.abort();
        assert_eq!(check.level, Level::Error, "{}", check.detail);
        assert!(check.detail.contains("protocol error"), "{}", check.detail);
    }

    #[tokio::test]
    async fn socket_check_unreachable_on_closed_port() {
        let url = closed_port_url().await;
        let check = evolution_socket_check(&url, evolution_key(), Duration::from_secs(5)).await;
        assert_eq!(check.level, Level::Error, "{}", check.detail);
        assert!(check.detail.contains("unreachable"), "{}", check.detail);
    }

    #[tokio::test]
    async fn socket_check_unreachable_on_timeout() {
        let (url, task) = start_fake(FakeMode::Silent).await;
        let check = evolution_socket_check(&url, evolution_key(), Duration::from_millis(400)).await;
        task.abort();
        assert_eq!(check.level, Level::Error, "{}", check.detail);
        assert!(check.detail.contains("unreachable"), "{}", check.detail);
    }

    #[tokio::test]
    async fn socket_check_missing_key_is_auth_refused_without_server() {
        let check =
            evolution_socket_check("http://127.0.0.1:1", None, Duration::from_secs(5)).await;
        assert_eq!(check.level, Level::Error, "{}", check.detail);
        assert!(check.detail.contains("auth refused"), "{}", check.detail);
        assert!(check.detail.contains(VAR_EVOLUTION), "{}", check.detail);
    }

    #[test]
    fn webhook_mode_has_no_socket_check() {
        let folder = temp_folder("webhook-mode");
        let mut config = config_em(&folder);
        config.evolution = Some(poph_types::EvolutionConfig {
            url_base: "http://127.0.0.1:8081".to_owned(),
            ..poph_types::EvolutionConfig::default()
        });
        let report = generate(Input {
            config: Ok(&config),
            file: None,
            secrets: &full_secrets(),
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        assert!(
            report.checks.iter().all(|v| v.name != SOCKET_CHECK_NAME),
            "{}",
            report.text()
        );
    }

    #[test]
    fn doctor_warns_while_first_admin_token_exists_without_reading_it() {
        let folder = temp_folder("first-token");
        let config = config_em(&folder);
        fs::create_dir_all(&config.data.directory).expect("data folder");
        let path = crate::managed::first_token_path(&config.data.directory);
        fs::write(&path, "pophg_secret-token-value\n").expect("writes token");
        let report = generate(Input {
            config: Ok(&config),
            file: None,
            secrets: &full_secrets(),
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        let line = achar(&report, "first admin token");
        assert_eq!(line.level, Level::Warning);
        assert!(line.detail.contains("cat"), "{}", line.detail);
        assert!(
            line.detail.contains(&path.display().to_string()),
            "{}",
            line.detail
        );
        assert!(!report.text().contains("secret-token-value"));
        assert!(!report.json().contains("secret-token-value"));

        fs::remove_file(&path).expect("removes token");
        let without = generate(Input {
            config: Ok(&config),
            file: None,
            secrets: &full_secrets(),
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        assert!(
            without
                .checks
                .iter()
                .all(|check| check.name != "first admin token")
        );
    }

    #[test]
    fn doctor_accepts_the_cipher_key_file_without_the_variable() {
        let folder = temp_folder("managed-key");
        let config = config_em(&folder);
        let path = crate::managed::cipher_key_path(&config.data.directory);
        fs::create_dir_all(path.parent().expect("parent")).expect("secrets folder");
        fs::write(&path, "managed-cipher-key-sentinel\n").expect("writes key");
        let secrets = crate::config::secrets(&Environment::from([(
            VAR_LLM_KEY_DEFAULT.to_owned(),
            "SEGREDO-LLM-XYZ-2".to_owned(),
        )]));
        let report = generate(Input {
            config: Ok(&config),
            file: None,
            secrets: &secrets,
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        let check = achar(&report, "variable POPH_CIPHER_KEY");
        assert_eq!(check.level, Level::Ok, "{}", check.detail);
        assert!(check.detail.contains("cipher.key"), "{}", check.detail);
        assert!(!report.has_error(), "{}", report.text());
        assert!(!report.text().contains("managed-cipher-key-sentinel"));
    }

    #[test]
    fn websocket_mode_checks_socket_and_never_prints_key() {
        let folder = temp_folder("websocket-mode");
        let mut config = config_em(&folder);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind closure");
        let addr = listener.local_addr().expect("closure address");
        drop(listener);
        config.evolution = Some(poph_types::EvolutionConfig {
            url_base: format!("http://{addr}"),
            inbound: EvolutionInbound::Websocket,
            ..poph_types::EvolutionConfig::default()
        });
        let secrets = crate::config::secrets(&Environment::from([
            (VAR_CIPHER.to_owned(), "SEGREDO-CIFRA-XYZ-1".to_owned()),
            (
                VAR_LLM_KEY_DEFAULT.to_owned(),
                "SEGREDO-LLM-XYZ-2".to_owned(),
            ),
            (VAR_EVOLUTION.to_owned(), EVOLUTION_KEY.to_owned()),
        ]));
        let report = generate(Input {
            config: Ok(&config),
            file: None,
            secrets: &secrets,
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        let line = achar(&report, SOCKET_CHECK_NAME);
        assert_eq!(line.level, Level::Error, "{}", line.detail);
        assert!(line.detail.contains("unreachable"), "{}", line.detail);
        assert!(report.has_error());
        assert!(!report.text().contains(EVOLUTION_KEY), "key leaked in text");
        assert!(!report.json().contains(EVOLUTION_KEY), "key leaked in JSON");
    }

    const TRANSCRIPTION_KEY: &str = "SEGREDO-TRANSCRICAO-XYZ-4";

    fn transcription_config() -> poph_types::config::TranscriptionConfig {
        poph_types::config::TranscriptionConfig {
            url_base: "https://openrouter.ai/api/v1".to_owned(),
            key_env: "OPENROUTER_API_KEY".to_owned(),
            model: "openai/whisper-large-v3-turbo".to_owned(),
            max_seconds: 120,
            language: String::new(),
            zero_data_retention: true,
        }
    }

    fn report_with_transcription(
        folder: &Path,
        configured: bool,
        environment: Option<&Environment>,
    ) -> Report {
        let mut config = config_em(folder);
        if configured {
            config.transcription = Some(transcription_config());
        }
        generate(Input {
            config: Ok(&config),
            file: None,
            secrets: &full_secrets(),
            llm_key: Some(&llm_key_for_test()),
            environment,
            agents_by_provider: None,
        })
    }

    #[test]
    fn media_disk_check_warns_below_ten_gib_and_is_ok_above_it() {
        let blobs = Path::new("/var/lib/poph/blobs");
        let low = media_disk_check_with(blobs, Some(9 * 1024 * 1024 * 1024));
        assert_eq!(low.name, "media disk");
        assert_eq!(low.level, Level::Warning);
        assert!(low.detail.contains("below 10 GiB"), "{}", low.detail);
        assert!(low.detail.contains("wait for space"), "{}", low.detail);
        let enough = media_disk_check_with(blobs, Some(11 * 1024 * 1024 * 1024));
        assert_eq!(enough.level, Level::Ok);
        assert!(
            enough.detail.contains("at least 10 GiB"),
            "{}",
            enough.detail
        );
        let unknown = media_disk_check_with(blobs, None);
        assert_eq!(unknown.level, Level::Ok);
        assert!(unknown.detail.contains("unknown"), "{}", unknown.detail);
    }

    #[test]
    fn transcription_check_is_off_without_the_section() {
        let folder = temp_folder("transcription-off");
        let report = report_with_transcription(&folder, false, None);
        let line = achar(&report, "transcription");
        assert_eq!(line.level, Level::Warning);
        assert!(line.detail.starts_with("off"), "{}", line.detail);
        assert!(!report.has_error(), "{}", report.text());
    }

    #[test]
    fn transcription_check_warns_when_the_key_is_missing() {
        let folder = temp_folder("transcription-no-key");
        let environment = Environment::new();
        let report = report_with_transcription(&folder, true, Some(&environment));
        let line = achar(&report, "transcription");
        assert_eq!(line.level, Level::Warning);
        assert!(
            line.detail.contains("key OPENROUTER_API_KEY missing"),
            "{}",
            line.detail
        );
        assert!(!report.has_error(), "{}", report.text());
    }

    #[test]
    fn transcription_check_is_configured_with_the_key_and_never_prints_it() {
        let folder = temp_folder("transcription-configured");
        let environment = Environment::from([(
            "OPENROUTER_API_KEY".to_owned(),
            TRANSCRIPTION_KEY.to_owned(),
        )]);
        let report = report_with_transcription(&folder, true, Some(&environment));
        let line = achar(&report, "transcription");
        assert_eq!(line.level, Level::Ok, "{}", line.detail);
        assert!(line.detail.starts_with("configured"), "{}", line.detail);
        assert!(
            line.detail.contains("openai/whisper-large-v3-turbo"),
            "{}",
            line.detail
        );
        assert!(
            line.detail.contains("OPENROUTER_API_KEY"),
            "{}",
            line.detail
        );
        assert!(!report.text().contains(TRANSCRIPTION_KEY));
        assert!(!report.json().contains(TRANSCRIPTION_KEY));
        assert!(!report.has_error(), "{}", report.text());
    }
}
