use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Subcommand};
use poph_server::cluster::{ClusterError, ClusterSummary, LiveCluster};
use poph_types::Secret;
use serde_json::json;

use crate::config;

#[derive(Debug, Subcommand)]
pub enum ClusterAction {
    #[command(
        about = "Shows the effective map (local instance, orgs per instance and fingerprint)"
    )]
    Show(ShowCluster),
    #[command(
        about = "Validates `cluster.toml` and lists the problems. Exit code 1 when there is any"
    )]
    Check(CheckCluster),
}

#[derive(Debug, Args)]
pub struct ShowCluster {
    #[arg(long, help = "JSON output (stable format, without secrets)")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct CheckCluster {
    #[arg(long, help = "JSON output (stable format, without secrets)")]
    pub json: bool,
    #[arg(
        long = "remote",
        help = "Queries the `/healthz` of each declared instance and compares the map between them: points out a divergent map, an unreachable instance and an instance that claims to be another (HR-50b-2)"
    )]
    pub remote: bool,
}

pub fn run(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    action: ClusterAction,
) -> ExitCode {
    let folder = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let file = config::resolve_file(flag.as_deref(), environment, &folder);
    let path = config::cluster_path(environment, file.as_deref(), &folder);
    let secret = config::cluster_secret(environment);
    match action {
        ClusterAction::Show(args) => show(&path, secret.as_ref(), args),
        ClusterAction::Check(args) => check(&path, secret.as_ref(), args),
    }
}

fn load_live(path: &Path, secret: Option<&Secret>) -> Result<LiveCluster, ClusterError> {
    let config = poph_server::cluster::load(path, secret)?;
    Ok(LiveCluster {
        path: path.to_path_buf(),
        config,
        secret: secret.cloned(),
    })
}

fn show(path: &Path, secret: Option<&Secret>, args: ShowCluster) -> ExitCode {
    match load_live(path, secret) {
        Ok(live) => {
            if args.json {
                println!("{}", show_json(&live));
            } else {
                print!("{}", show_text(&live));
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            if args.json {
                println!("{}", check_json(path, None, &error.problems(), None));
            }
            eprintln!("{error}");
            ExitCode::from(1)
        }
    }
}

fn check(path: &Path, secret: Option<&Secret>, args: CheckCluster) -> ExitCode {
    match load_live(path, secret) {
        Ok(live) => {
            let remote = if args.remote {
                match query_remote(&live) {
                    Ok(diagnostics) => diagnostics,
                    Err(reason) => {
                        eprintln!("{reason}");
                        return ExitCode::from(1);
                    }
                }
            } else {
                Vec::new()
            };
            let remote_problems = collect_remote_problems(&remote);
            if args.json {
                println!(
                    "{}",
                    check_json(
                        path,
                        Some(&live),
                        &[],
                        args.remote.then_some(remote.as_slice()),
                    )
                );
            } else if live.declares_cluster() {
                println!("Valid cluster map: {}", path.display());
                println!("  {} instance(s)", live.config.instances.len());
                println!("  fingerprint: {}", live.fingerprint());
                println!(
                    "  shared secret: {}",
                    if live.secret.is_some() {
                        format!("set ({})", config::VAR_CLUSTER_SECRET)
                    } else {
                        "not set".to_owned()
                    }
                );
                if args.remote {
                    print!("{}", remote_text(&live, &remote));
                }
            } else {
                println!(
                    "No cluster.toml at {}: single-instance mode (every org lives in this \
                     instance).",
                    path.display()
                );
                println!("Nothing to fix.");
            }
            if remote_problems.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Err(error) => {
            if args.json {
                println!("{}", check_json(path, None, &error.problems(), None));
            } else {
                println!("Cluster map with a problem at {}:", path.display());
                for problem in error.problems() {
                    println!("  - {problem}");
                }
            }
            eprintln!("{error}");
            ExitCode::from(1)
        }
    }
}

fn orgs_per_instance(summary: &ClusterSummary) -> BTreeMap<String, Vec<String>> {
    let mut per_instance: BTreeMap<String, Vec<String>> = summary
        .instances
        .iter()
        .map(|instance| (instance.id.clone(), Vec::new()))
        .collect();
    for (org, destination) in &summary.orgs {
        per_instance
            .entry(destination.clone())
            .or_default()
            .push(org.clone());
    }
    for orgs in per_instance.values_mut() {
        orgs.sort();
    }
    per_instance
}

fn show_text(live: &LiveCluster) -> String {
    let summary = live.summary();
    let mut output = String::from("POP Harness: cluster\n");
    if summary.mode == "instancia_unica" {
        output.push_str(
            "mode: single instance (no cluster.toml: every org lives in this instance)\n",
        );
        output.push_str(&format!("file: {} (does not exist)\n", live.path.display()));
    } else {
        output.push_str(&format!(
            "mode: cluster ({} instance(s))\n",
            summary.instances.len()
        ));
        output.push_str(&format!("file: {}\n", live.path.display()));
        output.push_str(&format!(
            "local instance: {}\n",
            if summary.instance_id.is_empty() {
                "(not set)"
            } else {
                &summary.instance_id
            }
        ));
        match summary.default_instance.as_deref() {
            Some(default) => output.push_str(&format!("default instance: {default}\n")),
            None => output.push_str(
                "default instance: the only declared instance (there is no default_instance)\n",
            ),
        }
        output.push_str("instances:\n");
        for instance in &summary.instances {
            output.push_str(&format!(
                "  {}{}  {}\n",
                if instance.local { "* " } else { "  " },
                instance.id,
                instance.url
            ));
        }
        output.push_str("orgs per instance:\n");
        for (instance, orgs) in orgs_per_instance(&summary) {
            if orgs.is_empty() {
                output.push_str(&format!("  {instance}: (no org in the map)\n"));
            } else {
                output.push_str(&format!("  {instance}: {}\n", orgs.join(", ")));
            }
        }
        if !summary.orgs.is_empty() && summary.default_instance.is_some() {
            output.push_str("  (orgs outside the map go to the default instance)\n");
        }
    }
    output.push_str(&format!(
        "shared secret: {}\n",
        if summary.secret_configured {
            format!("set ({})", config::VAR_CLUSTER_SECRET)
        } else {
            "not set".to_owned()
        }
    ));
    output.push_str(&format!("fingerprint: {}\n", live.fingerprint()));
    output.push_str(&format!(
        "map fingerprint (without the local instance): {}\n",
        live.map_fingerprint()
    ));
    output
}

fn show_json(live: &LiveCluster) -> String {
    let value = json!({
        "versao_relatorio": 1,
        "arquivo": live.path.display().to_string(),
        "fingerprint": live.fingerprint(),
        "fingerprint_mapa": live.map_fingerprint(),
        "mapa": live.summary(),
    });
    serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
}

fn check_json(
    path: &Path,
    live: Option<&LiveCluster>,
    problems: &[String],
    remote: Option<&[poph_server::cluster::RemoteDiagnostic]>,
) -> String {
    let remote_problems = remote.map(collect_remote_problems).unwrap_or_default();
    let (ok, fingerprint, instances, orgs) = match live {
        Some(current) if problems.is_empty() => (
            remote_problems.is_empty(),
            Some(current.fingerprint()),
            current.config.instances.len(),
            current.config.orgs.len(),
        ),
        _ => (false, None, 0, 0),
    };
    let value = json!({
        "versao_relatorio": 1,
        "ok": ok,
        "arquivo": path.display().to_string(),
        "fingerprint": fingerprint,
        "fingerprint_mapa": live.map(|current| current.map_fingerprint()),
        "instancias": instances,
        "orgs_no_mapa": orgs,
        "problemas": problems,
        "problemas_remotos": remote_problems,
        "remoto": remote,
    });
    serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
}

fn query_remote(live: &LiveCluster) -> Result<Vec<poph_server::cluster::RemoteDiagnostic>, String> {
    if !live.declares_cluster() || live.config.instances.len() <= 1 {
        return Ok(Vec::new());
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("could not start the remote query: {error}"))?;
    Ok(runtime.block_on(poph_server::cluster::check_remote_instances(&live.config)))
}

fn collect_remote_problems(remote: &[poph_server::cluster::RemoteDiagnostic]) -> Vec<String> {
    remote
        .iter()
        .filter(|diagnostic| !diagnostic.ok())
        .map(|diagnostic| {
            let reason = diagnostic
                .message
                .clone()
                .unwrap_or_else(|| diagnostic.status.to_owned());
            format!("{} ({}): {reason}", diagnostic.instance, diagnostic.url)
        })
        .collect()
}

fn remote_text(live: &LiveCluster, remote: &[poph_server::cluster::RemoteDiagnostic]) -> String {
    let mut output = format!("remote query (local map: {}):\n", live.map_fingerprint());
    if remote.is_empty() {
        output.push_str("  (no neighbouring instance declared)\n");
        return output;
    }
    for diagnostic in remote {
        output.push_str(&diagnostic.line());
        output.push('\n');
    }
    let problems = remote.iter().filter(|d| !d.ok()).count();
    if problems == 0 {
        output.push_str("  every instance answers with the same map\n");
    } else {
        output.push_str(&format!("  {problems} instance(s) with a problem\n"));
    }
    output
}
