use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Subcommand};
use poph_retention::config::days_of_org;
use poph_retention::{
    ExecutionReport, HarnessDatabase, Options, OrgReport, Situation, Warehouse, run_all, run_org,
};
use poph_store::Store;
use poph_types::HarnessConfig;
use serde_json::{Value, json};

use crate::config;
use crate::support::{failure, print_json, resolve_org};

const REPORT_VERSION: u64 = 1;

#[derive(Debug, Subcommand)]
pub enum RetentionAction {
    #[command(
        about = "Deletes expired history. Use `--dry-run` to see what would go, without deleting"
    )]
    Run(RunArgs),
    #[command(about = "Shows how many days of history each org keeps (`--org` for a single one)")]
    Show(ShowArgs),
}

#[derive(Debug, Args)]
pub struct RunArgs {
    #[arg(long, help = "Only counts and lists what would go. Deletes nothing")]
    dry_run: bool,
    #[arg(long, help = "JSON output (stable format, with `versao_relatorio`)")]
    json: bool,
}

#[derive(Debug, Args)]
pub struct ShowArgs {
    #[arg(long, help = "JSON output (stable format, with `versao_relatorio`)")]
    json: bool,
}

pub fn run(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    org: Option<&str>,
    action: RetentionAction,
) -> ExitCode {
    let (store, harness_config) = match open_store(flag, environment) {
        Ok(pair) => pair,
        Err(error) => return failure(error),
    };
    match action {
        RetentionAction::Run(args) => run_sweep(&store, &harness_config, org, args),
        RetentionAction::Show(args) => show_settings(&store, &harness_config, org, args),
    }
}

fn open_store(
    flag: Option<PathBuf>,
    environment: &config::Environment,
) -> Result<(Store, HarnessConfig), String> {
    let current_dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let config_path = config::resolve_file(flag.as_deref(), environment, &current_dir);
    let harness_config = config::load(config_path.as_deref(), environment)
        .map_err(|error| format!("invalid configuration: {error}"))?;
    let store = Store::open(&harness_config)
        .map_err(|error| format!("could not open the database: {error}"))?;
    Ok((store, harness_config))
}

fn run_sweep(
    store: &Store,
    harness_config: &HarnessConfig,
    org: Option<&str>,
    args: RunArgs,
) -> ExitCode {
    let warehouse = HarnessDatabase::new(store, harness_config.blobs());
    let now = poph_store::system_now();
    let options = Options::new(now, harness_config.retention.days, args.dry_run, "cli");

    let result = match org {
        Some(org_ref) => resolve_org(store, org_ref)
            .and_then(|id| run_org(&warehouse, id, &options).map_err(|error| error.to_string()))
            .map(|report| ExecutionReport {
                now_ms: now,
                simulation: args.dry_run,
                orgs: vec![report],
            }),
        None => run_all(&warehouse, &options).map_err(|error| error.to_string()),
    };
    let report = match result {
        Ok(report) => report,
        Err(error) => return failure(error),
    };

    if args.json {
        print_json(&json_run(&report));
    } else {
        print_run(&report);
    }
    let has_failure = report
        .orgs
        .iter()
        .any(|org| org.situation == Situation::Failed);
    if has_failure {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn show_settings(
    store: &Store,
    harness_config: &HarnessConfig,
    org: Option<&str>,
    args: ShowArgs,
) -> ExitCode {
    let warehouse = HarnessDatabase::new(store, harness_config.blobs());
    let orgs = match org {
        Some(org_ref) => match resolve_org(store, org_ref).and_then(|id| {
            warehouse
                .org(id)
                .map(|org| vec![org])
                .map_err(|error| error.to_string())
        }) {
            Ok(orgs) => orgs,
            Err(error) => return failure(error),
        },
        None => match warehouse.orgs() {
            Ok(orgs) => orgs,
            Err(error) => return failure(error.to_string()),
        },
    };

    let default_days = harness_config.retention.days;
    let rows: Vec<Value> = orgs
        .iter()
        .map(|org| {
            let has_org_override = has_retention_override(&org.config_json);
            match days_of_org(&org.slug, &org.config_json, default_days) {
                Ok(days) => json!({
                    "org_id": org.id.to_string(),
                    "slug": org.slug,
                    "dias": days,
                    "origem": if has_org_override { "org" } else { "padrao" },
                    "erro": Value::Null,
                }),
                Err(error) => json!({
                    "org_id": org.id.to_string(),
                    "slug": org.slug,
                    "dias": Value::Null,
                    "origem": if has_org_override { "org" } else { "padrao" },
                    "erro": error.to_string(),
                }),
            }
        })
        .collect();
    let has_error = rows.iter().any(|row| !row["erro"].is_null());

    if args.json {
        print_json(&json!({
            "versao_relatorio": REPORT_VERSION,
            "padrao_dias": default_days,
            "orgs": rows,
        }));
    } else {
        print_show(default_days, &rows);
    }
    if has_error {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn has_retention_override(config_json: &str) -> bool {
    serde_json::from_str::<Value>(config_json)
        .ok()
        .and_then(|value| value.get("retencao")?.get("dias").cloned())
        .is_some()
}

fn json_run(report: &ExecutionReport) -> Value {
    let mut value = serde_json::to_value(report).unwrap_or_else(|_| json!({}));
    if let Some(object) = value.as_object_mut() {
        object.insert("versao_relatorio".to_owned(), json!(REPORT_VERSION));
    }
    value
}

fn print_run(report: &ExecutionReport) {
    if report.simulation {
        println!("POP Harness: history retention (simulation: nothing will be deleted)\n");
    } else {
        println!("POP Harness: history retention\n");
    }
    if report.orgs.is_empty() {
        println!("No org to sweep.");
        return;
    }
    for org in &report.orgs {
        print_org(org, report.simulation);
    }
}

fn print_org(org: &OrgReport, simulation: bool) {
    let status_label = match org.situation {
        Situation::Swept if simulation => "simulated",
        Situation::Swept => "swept",
        Situation::Skipped => "skipped",
        Situation::Failed => "error",
    };
    println!("Org {}: {status_label}", org.slug);
    if let Some(days) = org.days {
        if days == 0 {
            println!("  Retention: never delete");
        } else {
            println!("  Retention: {days} days");
        }
    }
    if let Some(database) = &org.database {
        let history_label = if simulation {
            "History that would go"
        } else {
            "History deleted"
        };
        println!(
            "  {history_label}: {} messages, {} attachments, {} turns, {} inbox entries, {} outbox entries, {} conversations",
            database.messages,
            database.attachments,
            database.turns,
            database.inbox,
            database.outbox,
            database.conversations
        );
        if !database.conversation_ids.is_empty() {
            println!(
                "  Affected conversations: {}",
                database.conversation_ids.join(", ")
            );
        }
        let files = if simulation {
            format!("{} would go", org.orphan_files.len())
        } else {
            format!(
                "{} deleted out of {} without owner",
                org.deleted_files,
                org.orphan_files.len()
            )
        };
        println!("  Files without owner: {files}");
    }
    if let Some(reason) = &org.reason {
        println!("  Reason: {reason}");
    }
    println!();
}

fn print_show(default_days: u32, rows: &[Value]) {
    println!("POP Harness: retention per org (instance default: {default_days} days)\n");
    if rows.is_empty() {
        println!("No org registered.");
        return;
    }
    for row in rows {
        let slug = row["slug"].as_str().unwrap_or("?");
        if let Some(error) = row["erro"].as_str() {
            println!("Org {slug}: invalid configuration. {error}");
            continue;
        }
        let days = row["dias"].as_u64().unwrap_or(0);
        let text = if days == 0 {
            "never delete".to_owned()
        } else {
            format!("{days} days")
        };
        let source = if row["origem"] == "org" {
            "set in the org"
        } else {
            "instance default"
        };
        println!("Org {slug}: {text} ({source})");
    }
}
