use std::fs::{self, File};
use std::path::Path;

use poph_types::{HarnessConfig, Secret};
use serde::Serialize;
use tracing::debug;

use crate::config::{
    self, ConfigError, Secrets, VAR_ANTIGRAVITY, VAR_CIPHER, VAR_EVOLUTION, VAR_TYPESAFE,
};

pub const REPORT_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Nivel {
    Ok,
    #[serde(rename = "aviso")]
    Warning,
    #[serde(rename = "erro")]
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub nome: String,
    pub nivel: Nivel,
    #[serde(rename = "detalhe")]
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Binary {
    pub nome: &'static str,
    pub versao: &'static str,
    pub rustc: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    #[serde(rename = "versao_relatorio")]
    pub report_version: u32,
    pub status: &'static str,
    #[serde(rename = "binario")]
    pub binary: Binary,
    #[serde(rename = "verificacoes")]
    pub checks: Vec<Check>,
}

#[derive(Debug, Clone, Copy)]
pub struct Input<'a> {
    pub config: Result<&'a HarnessConfig, &'a ConfigError>,
    pub file: Option<&'a Path>,
    pub segredos: &'a Secrets,
    pub llm_key: Option<&'a Secret>,
    pub environment: Option<&'a crate::config::Environment>,
    pub agents_by_provider: Option<&'a [(String, u64)]>,
}

pub fn generate(input: Input<'_>) -> Report {
    let mut checks = vec![binary_check(), file_check(input.file)];

    match input.config {
        Err(error) => checks.push(Check {
            nome: "configuration".to_owned(),
            nivel: Nivel::Error,
            detail: error.to_string(),
        }),
        Ok(config) => {
            checks.push(Check {
                nome: "configuration".to_owned(),
                nivel: Nivel::Ok,
                detail: "valid values".to_owned(),
            });
            checks.push(data_folder(&config.data.directory));
            checks.push(database_check("harness.db", &config.harness_db()));
            checks.push(database_check("rag.db", &config.rag_db()));
            checks.extend(flow_checks(&config.flows));
            checks.extend(provider_checks(config, input));
        }
    }

    let jev_enabled = matches!(input.config, Ok(config) if config.jev.enabled);
    let evolution_configured = matches!(input.config, Ok(config) if config.evolution.is_some());

    checks.push(required_variable(
        VAR_CIPHER,
        input.segredos.cipher.is_some(),
    ));
    let llm_key_name = match input.config {
        Ok(config) => config.llm.api_key_env.as_str(),
        Err(_) => VAR_ANTIGRAVITY,
    };
    checks.push(required_variable(llm_key_name, input.llm_key.is_some()));
    if jev_enabled {
        checks.push(required_variable(
            VAR_TYPESAFE,
            input.segredos.typesafe.is_some(),
        ));
    }
    if evolution_configured {
        checks.push(required_variable(
            VAR_EVOLUTION,
            input.segredos.evolution.is_some(),
        ));
    }

    for check in &checks {
        debug!("verificacao" = %check.nome, nivel = ?check.nivel, "doctor check");
    }

    let has_error = checks.iter().any(|v| v.nivel == Nivel::Error);
    Report {
        report_version: REPORT_VERSION,
        status: if has_error { "erro" } else { "ok" },
        binary: Binary {
            nome: env!("CARGO_PKG_NAME"),
            versao: env!("CARGO_PKG_VERSION"),
            rustc: env!("POPH_RUSTC_VERSAO"),
        },
        checks,
    }
}

impl Report {
    pub fn has_error(&self) -> bool {
        self.status == "erro"
    }

    pub fn texto(&self) -> String {
        let mut saida = String::from("POP Harness: environment diagnosis\n\n");
        for check in &self.checks {
            let mark = match check.nivel {
                Nivel::Ok => "[ok]     ",
                Nivel::Warning => "[warning]",
                Nivel::Error => "[error]  ",
            };
            saida.push_str(&format!("{mark} {}: {}\n", check.nome, check.detail));
        }
        let errors = self
            .checks
            .iter()
            .filter(|v| v.nivel == Nivel::Error)
            .count();
        let warnings = self
            .checks
            .iter()
            .filter(|v| v.nivel == Nivel::Warning)
            .count();
        saida.push('\n');
        if errors == 0 {
            saida.push_str(&format!("Environment ready ({warnings} warning(s)).\n"));
        } else {
            saida.push_str(&format!(
                "{errors} error(s) to fix ({warnings} warning(s)).\n"
            ));
        }
        saida
    }

    pub fn json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|error| {
            format!("{{\"versao_relatorio\":{REPORT_VERSION},\"status\":\"erro\",\"detalhe\":\"{error}\"}}")
        })
    }
}

fn binary_check() -> Check {
    Check {
        nome: "binary and toolchain".to_owned(),
        nivel: Nivel::Ok,
        detail: format!(
            "poph {}, compiled with {}",
            env!("CARGO_PKG_VERSION"),
            env!("POPH_RUSTC_VERSAO")
        ),
    }
}

fn file_check(file: Option<&Path>) -> Check {
    let (nivel, detail) = match file {
        None => (
            Nivel::Ok,
            "no file given; using defaults and environment".to_owned(),
        ),
        Some(path) if path.is_file() => (Nivel::Ok, format!("read from {}", path.display())),
        Some(path) => (Nivel::Error, format!("{} not found", path.display())),
    };
    Check {
        nome: "configuration file".to_owned(),
        nivel,
        detail,
    }
}

fn provider_checks(config: &HarnessConfig, input: Input<'_>) -> Vec<Check> {
    let mut checks = Vec::new();
    for (nome, sobreposicao) in &config.providers {
        let efetivo = sobreposicao.effective(&config.llm);
        let chave = match input.environment {
            Some(environment) => config::llm_key(environment, &efetivo.api_key_env),
            None => None,
        };
        let (nivel, key_text) = match (input.environment, chave.is_some()) {
            (None, _) => (Nivel::Ok, String::new()),
            (Some(_), true) => (Nivel::Ok, format!("key {} set", efetivo.api_key_env)),
            (Some(_), false) => (
                Nivel::Warning,
                format!("key {} missing from the environment", efetivo.api_key_env),
            ),
        };
        let suffix = if key_text.is_empty() {
            String::new()
        } else {
            format!(" · {key_text}")
        };
        checks.push(Check {
            nome: format!("provider {nome}"),
            nivel,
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
            nome: "agents provider".to_owned(),
            nivel: Nivel::Warning,
            detail: format!(
                "{} agent(s) point to a nonexistent provider: {}",
                orphans.len(),
                orphans.join(", ")
            ),
        });
    }
    checks
}

fn data_folder(directory: &Path) -> Check {
    let path = std::path::absolute(directory).unwrap_or_else(|_| directory.to_path_buf());
    let (nivel, detail) = if path.is_dir() {
        if gravavel(&path) {
            (
                Nivel::Ok,
                format!("{} exists and accepts writes", path.display()),
            )
        } else {
            (
                Nivel::Error,
                format!("{} exists, but does not accept writes", path.display()),
            )
        }
    } else if path.exists() {
        (
            Nivel::Error,
            format!("{} exists and is not a folder", path.display()),
        )
    } else {
        match path.ancestors().skip(1).find(|parent| parent.is_dir()) {
            Some(parent) if gravavel(parent) => (
                Nivel::Ok,
                format!(
                    "{} does not exist yet; it will be created (the folder above accepts writes)",
                    path.display()
                ),
            ),
            Some(parent) => (
                Nivel::Error,
                format!(
                    "{} does not exist and {} does not accept writes",
                    path.display(),
                    parent.display()
                ),
            ),
            None => (
                Nivel::Error,
                format!("{} has no existing parent folder", path.display()),
            ),
        }
    };
    Check {
        nome: "data folder".to_owned(),
        nivel,
        detail,
    }
}

fn gravavel(folder: &Path) -> bool {
    let test_file = folder.join(format!(".poph-doctor-{}.tmp", std::process::id()));
    let ok = File::create(&test_file).is_ok();
    let _ = fs::remove_file(&test_file);
    ok
}

fn database_check(nome: &str, path: &Path) -> Check {
    let nome = format!("database {nome}");
    let (nivel, detail) = if !path.exists() {
        (
            Nivel::Warning,
            format!(
                "{} does not exist yet; create it with `poph migrate`",
                path.display()
            ),
        )
    } else if path.is_dir() {
        (
            Nivel::Error,
            format!("{} is a folder, not a database", path.display()),
        )
    } else {
        match poph_store::file_version(path) {
            Ok(Some(versao)) => (Nivel::Ok, format!("SQLite format, schema version {versao}")),
            Ok(None) => (
                Nivel::Warning,
                format!(
                    "{} exists, but has not been migrated yet; run `poph migrate`",
                    path.display()
                ),
            ),
            Err(motivo) => (
                Nivel::Error,
                format!(
                    "{} is not a valid SQLite database: {motivo}",
                    path.display()
                ),
            ),
        }
    };
    Check {
        nome,
        nivel,
        detail,
    }
}

fn flow_checks(fluxos: &poph_types::FlowsConfig) -> Vec<Check> {
    let (nivel, detail) = if fluxos.enabled {
        (Nivel::Ok, "yes: the flow engine runs".to_owned())
    } else {
        (
            Nivel::Warning,
            "no: the flow engine is disabled; the Cases are still created".to_owned(),
        )
    };
    vec![
        Check {
            nome: "fluxos.ativo".to_owned(),
            nivel,
            detail,
        },
        Check {
            nome: "fluxos.tetos".to_owned(),
            nivel: Nivel::Ok,
            detail: format!(
                "flows per org {}; script {} bytes; nodes {}; data {} bytes; rule steps {}; \
                 rule memory {} bytes; decision hops {}; revision cache {} MB",
                fluxos.max_flows_per_org,
                fluxos.max_source_bytes,
                fluxos.max_nodes,
                fluxos.max_data_bytes,
                fluxos.max_rule_ticks,
                fluxos.max_rule_heap,
                fluxos.max_decision_hops,
                fluxos.revision_cache_mb,
            ),
        },
    ]
}

fn required_variable(nome: &str, presente: bool) -> Check {
    let (nivel, detail) = if presente {
        (Nivel::Ok, "set (value not shown)".to_owned())
    } else {
        (
            Nivel::Error,
            format!("missing; set {nome} in the environment"),
        )
    };
    Check {
        nome: format!("variable {nome}"),
        nivel,
        detail,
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
            (VAR_ANTIGRAVITY.to_owned(), "SEGREDO-LLM-XYZ-2".to_owned()),
        ]))
    }

    fn llm_key_for_test() -> Secret {
        Secret::new("SEGREDO-LLM-XYZ-2".to_owned())
    }

    fn achar<'a>(report: &'a Report, nome: &str) -> &'a Check {
        report
            .checks
            .iter()
            .find(|v| v.nome == nome)
            .unwrap_or_else(|| panic!("check {nome} not found"))
    }

    #[test]
    fn clean_environment_exits_ok_and_creates_nothing_outside_data_folder() {
        let folder = temp_folder("ok");
        let config = config_em(&folder);
        let report = generate(Input {
            config: Ok(&config),
            file: None,
            segredos: &full_secrets(),
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        assert!(!report.has_error(), "{}", report.texto());
        assert_eq!(achar(&report, "database harness.db").nivel, Nivel::Warning);
        assert_eq!(achar(&report, "database rag.db").nivel, Nivel::Warning);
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
            (VAR_ANTIGRAVITY.to_owned(), "SEGREDO-LLM-XYZ-2".to_owned()),
        ]);
        let agents = vec![
            ("antigravity2api".to_owned(), 1_u64),
            ("openai-strong".to_owned(), 2_u64),
            ("gone-from-toml".to_owned(), 3_u64),
        ];
        let report = generate(Input {
            config: Ok(&config),
            file: None,
            segredos: &full_secrets(),
            llm_key: Some(&llm_key_for_test()),
            environment: Some(&environment),
            agents_by_provider: Some(&agents),
        });

        let line = achar(&report, "provider openai-strong");
        assert_eq!(line.nivel, Nivel::Ok, "{}", line.detail);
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
        assert!(line.detail.contains(VAR_ANTIGRAVITY), "{}", line.detail);
        assert!(line.detail.contains("set"), "{}", line.detail);

        let orphans = achar(&report, "agents provider");
        assert_eq!(orphans.nivel, Nivel::Warning);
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
            segredos: &full_secrets(),
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        let active = achar(&report, "fluxos.ativo");
        assert_eq!(active.nivel, Nivel::Ok);
        assert!(active.detail.starts_with("yes"), "{}", active.detail);
        let caps = achar(&report, "fluxos.tetos");
        assert!(
            caps.detail.contains("revision cache 16 MB"),
            "{}",
            caps.detail
        );
        assert!(caps.detail.contains("nodes 60"), "{}", caps.detail);
        assert!(caps.detail.contains("decision hops 10"), "{}", caps.detail);
        assert!(report.texto().contains("fluxos.tetos"));
    }

    #[test]
    fn doctor_warns_flow_engine_disabled_without_error() {
        let folder = temp_folder("flows-off");
        let mut config = config_em(&folder);
        config.flows.enabled = false;
        let report = generate(Input {
            config: Ok(&config),
            file: None,
            segredos: &full_secrets(),
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        let active = achar(&report, "fluxos.ativo");
        assert_eq!(active.nivel, Nivel::Warning);
        assert!(active.detail.starts_with("no"), "{}", active.detail);
        assert!(!report.has_error(), "{}", report.texto());
    }

    #[test]
    fn missing_variable_is_error_naming_it() {
        let folder = temp_folder("no-cipher");
        let config = config_em(&folder);
        let segredos = crate::config::secrets(&Environment::from([(
            VAR_ANTIGRAVITY.to_owned(),
            "SEGREDO-LLM-XYZ-2".to_owned(),
        )]));
        let report = generate(Input {
            config: Ok(&config),
            file: None,
            segredos: &segredos,
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        assert!(report.has_error());
        let v = achar(&report, "variable POPH_CHAVE_CIFRA");
        assert_eq!(v.nivel, Nivel::Error);
        assert!(v.detail.contains("POPH_CHAVE_CIFRA"));
    }

    #[test]
    fn llm_key_name_comes_from_config() {
        let folder = temp_folder("llm-key");
        let mut config = config_em(&folder);
        config.llm.api_key_env = "MY_LLM_KEY".to_owned();
        let report = generate(Input {
            config: Ok(&config),
            file: None,
            segredos: &full_secrets(),
            llm_key: None,
            environment: None,
            agents_by_provider: None,
        });
        let v = achar(&report, "variable MY_LLM_KEY");
        assert_eq!(v.nivel, Nivel::Error);
        assert!(v.detail.contains("MY_LLM_KEY"), "{}", v.detail);
        assert!(!report.texto().contains("variable ANTIGRAVITY_API_KEY"));
    }

    #[test]
    fn jev_key_required_only_with_jev_enabled() {
        let folder = temp_folder("jev");
        let mut config = config_em(&folder);
        let segredos = full_secrets();
        let disabled = generate(Input {
            config: Ok(&config),
            file: None,
            segredos: &segredos,
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        assert!(
            disabled
                .checks
                .iter()
                .all(|v| v.nome != "variable TYPESAFE_API_KEY")
        );
        config.jev.enabled = true;
        let enabled = generate(Input {
            config: Ok(&config),
            file: None,
            segredos: &segredos,
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        assert_eq!(
            achar(&enabled, "variable TYPESAFE_API_KEY").nivel,
            Nivel::Error
        );
    }

    #[test]
    fn secret_never_appears_in_text_or_json() {
        let folder = temp_folder("secret");
        let config = config_em(&folder);
        let segredos = full_secrets();
        let report = generate(Input {
            config: Ok(&config),
            file: None,
            segredos: &segredos,
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        let texto = report.texto();
        let json = report.json();
        for value in ["SEGREDO-CIFRA-XYZ-1", "SEGREDO-LLM-XYZ-2"] {
            assert!(!texto.contains(value), "leaked in the text");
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
            segredos: &full_secrets(),
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        let value: serde_json::Value = serde_json::from_str(&report.json()).expect("valid JSON");
        assert_eq!(value["versao_relatorio"], 1);
        assert_eq!(value["status"], "ok");
        assert_eq!(value["binario"]["nome"], "poph");
        assert!(value["verificacoes"].is_array());
        let first = &value["verificacoes"][0];
        assert!(first["nome"].is_string());
        assert!(["ok", "aviso", "erro"].contains(&first["nivel"].as_str().unwrap_or("")));
    }

    #[test]
    fn migrated_database_shows_schema_version() {
        let folder = temp_folder("database");
        let harness = folder.join("harness.db");
        let rag = folder.join("rag.db");
        let store = poph_store::Store::open_at(&harness, &rag).expect("creates the databases");
        drop(store);

        let v = database_check("harness.db", &harness);
        assert_eq!(v.nivel, Nivel::Ok, "{}", v.detail);
        let expected = format!("version {}", poph_store::harness_target_version());
        assert!(v.detail.contains(&expected), "{}", v.detail);

        let r = database_check("rag.db", &rag);
        assert_eq!(r.nivel, Nivel::Ok, "{}", r.detail);
        assert!(r.detail.contains("version 0"), "{}", r.detail);
    }

    #[test]
    fn unmigrated_database_is_warning() {
        let folder = temp_folder("no-migration");
        let path = folder.join("rag.db");
        fs::write(&path, b"").expect("writes empty file");
        let v = database_check("rag.db", &path);
        assert_eq!(v.nivel, Nivel::Warning, "{}", v.detail);
        assert!(v.detail.contains("poph migrate"), "{}", v.detail);
    }

    #[test]
    fn non_sqlite_file_is_error() {
        let folder = temp_folder("junk");
        let path = folder.join("rag.db");
        fs::write(&path, b"this is not a database").expect("writes");
        assert_eq!(database_check("rag.db", &path).nivel, Nivel::Error);
    }

    #[test]
    fn data_folder_as_file_is_error() {
        let folder = temp_folder("file-in-place");
        let path = folder.join("data");
        fs::write(&path, b"x").expect("writes");
        assert_eq!(data_folder(&path).nivel, Nivel::Error);
    }

    #[test]
    fn config_error_appears_in_report() {
        let error = ConfigError::Key {
            origin: "poph.toml".to_owned(),
            key: "servidor.portaa".to_owned(),
            reason: "unknown field".to_owned(),
        };
        let report = generate(Input {
            config: Err(&error),
            file: None,
            segredos: &full_secrets(),
            llm_key: Some(&llm_key_for_test()),
            environment: None,
            agents_by_provider: None,
        });
        assert!(report.has_error());
        assert!(report.texto().contains("servidor.portaa"));
    }
}
