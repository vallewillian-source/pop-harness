use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::Args;
use poph_server::ServerState;
use poph_store::Store;
use poph_store::harness_target_version;

use crate::assembly;
use crate::config;

#[derive(Debug, Args)]
pub struct ServeArgs {
    #[arg(
        long = "address-only",
        help = "Prints the address and exits (useful for test scripts)"
    )]
    pub address_only: bool,
    #[arg(
        long = "stop-on-stdin-eof",
        help = "Stops gracefully when standard input reaches end-of-file or errors"
    )]
    pub stop_on_stdin_eof: bool,
    #[arg(
        long,
        help = "Managed mode: cipher key and first admin token in the data folder, with database backups before migration"
    )]
    pub managed: bool,
}

#[derive(Debug, Args)]
pub struct OpenapiArgs {
    #[arg(
        long,
        value_name = "FILE",
        help = "Writes the document to the file (without it, prints to standard output)"
    )]
    pub out: Option<PathBuf>,
}

pub fn run(flag: Option<PathBuf>, environment: &config::Environment, args: ServeArgs) -> ExitCode {
    let folder = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let file = config::resolve_file(flag.as_deref(), environment, &folder);
    let mut configuration = match config::load(file.as_deref(), environment) {
        Ok(configuration) => configuration,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };
    if let Err(error) = crate::logs::start(
        &configuration.log,
        environment
            .get(crate::logs::VAR_RUST_LOG)
            .map(String::as_str),
    ) {
        eprintln!("{error}");
        return ExitCode::from(1);
    }
    let managed = if args.managed {
        match crate::managed::prepare(&mut configuration, environment) {
            Ok(managed) => Some(managed),
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::from(1);
            }
        }
    } else {
        None
    };
    let managed_key = managed.as_ref().map(|prepared| prepared.cipher_key.clone());
    if let Err(error) = check_migration(&configuration) {
        eprintln!("{error}");
        return ExitCode::from(1);
    }
    let cluster_path = config::cluster_path(environment, file.as_deref(), &folder);
    let cluster_secret = config::cluster_secret(environment);
    let cluster = match poph_server::cluster::load(&cluster_path, cluster_secret.as_ref()) {
        Ok(config) => poph_server::cluster::LiveCluster {
            path: cluster_path.clone(),
            config,
            secret: cluster_secret,
        },
        Err(error) => {
            eprintln!("cluster: {error}");
            return ExitCode::from(1);
        }
    };
    tracing::info!(
        target: "poph::server",
        mode = cluster.mode(),
        file = %cluster.path.display(),
        instances = cluster.config.instances.len(),
        orgs_in_map = cluster.config.orgs.len(),
        fingerprint = %cluster.fingerprint(),
        "cluster"
    );
    let secrets = config::secrets(environment);
    let evolution_runtime = match (configuration.evolution.as_ref(), secrets.evolution.clone()) {
        (Some(evolution), Some(key)) => {
            match poph_server::evolution::EvolutionRuntime::new(evolution.url_base.clone(), key) {
                Ok(runtime) => Some(runtime),
                Err(error) => {
                    eprintln!("Evolution environment: {error}");
                    return ExitCode::from(1);
                }
            }
        }
        _ => None,
    };
    let channels = match poph_server::evolution::channels_from_config(
        &configuration,
        secrets.evolution.clone(),
        &|name: &str| {
            environment
                .get(name)
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        },
    ) {
        Ok(channels) => channels,
        Err(error) => {
            eprintln!("Evolution instances: {error}");
            return ExitCode::from(1);
        }
    };

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("could not start the server runtime: {error}");
            return ExitCode::from(1);
        }
    };

    runtime.block_on(async move {
        let store = match Store::open(&configuration) {
            Ok(store) => Arc::new(store),
            Err(error) => {
                eprintln!("could not open the database: {error}");
                return ExitCode::from(1);
            }
        };
        let state = match ServerState::new(Arc::clone(&store), configuration.clone()) {
            Ok(state) => {
                let state = state
                    .with_evolution_channels(channels)
                    .with_cluster(cluster);
                let state = match managed_key {
                    Some(key) => state.with_encryption_key(Some(key)),
                    None => state,
                };
                match evolution_runtime {
                    Some(runtime) => state.with_evolution_runtime(runtime),
                    None => state,
                }
            }
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::from(1);
            }
        };
        let state = match wire_turn(state, &configuration, environment, &store).await {
            Ok(state) => state,
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::from(1);
            }
        };
        let address =
            std::net::SocketAddr::new(configuration.server.address, configuration.server.port);
        let listener = match tokio::net::TcpListener::bind(address).await {
            Ok(listener) => listener,
            Err(error) => {
                eprintln!("could not open {address}: {error}");
                return ExitCode::from(1);
            }
        };

        if args.address_only {
            println!("{address}");
        } else {
            println!("POP Harness: server at http://{address}");
            println!("  API:      /admin/v1  (Bearer; OpenAPI em /admin/v1/openapi.json)");
            println!("  Health:   /healthz");
            println!("  Metrics:  /metrics");
            println!("\nCtrl-C stops it.");
        }
        tracing::info!(target: "poph::server", %address, "server is up");

        let stop_on_stdin_eof = args.stop_on_stdin_eof;
        let desligamento = async move {
            #[cfg(unix)]
            let mut terminate =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
            #[cfg(unix)]
            let terminate_future = async {
                match terminate.as_mut() {
                    Some(signal) => {
                        signal.recv().await;
                    }
                    None => {
                        std::future::pending::<()>().await;
                    }
                }
            };
            #[cfg(not(unix))]
            let terminate_future = std::future::pending::<()>();
            let mut stdin_receiver = None;
            if stop_on_stdin_eof {
                let (sender, receiver) = tokio::sync::oneshot::channel::<()>();
                stdin_receiver = Some(receiver);
                std::thread::spawn(move || {
                    use std::io::Read as _;
                    let mut stdin = std::io::stdin().lock();
                    let mut buffer = [0u8; 1024];
                    loop {
                        match stdin.read(&mut buffer) {
                            Ok(0) => break,
                            Ok(_) => {}
                            Err(_) => break,
                        }
                    }
                    let _ = sender.send(());
                });
            }
            let stdin_future = async move {
                match stdin_receiver {
                    Some(receiver) => {
                        let _ = receiver.await;
                    }
                    None => {
                        std::future::pending::<()>().await;
                    }
                }
            };
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = terminate_future => {}
                _ = stdin_future => {}
            }
            println!("\nthe server is shutting down…");
        };
        match poph_server::serve_at(listener, state, desligamento).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("the server stopped with an error: {error}");
                ExitCode::from(1)
            }
        }
    })
}

async fn wire_turn(
    state: ServerState,
    configuration: &poph_types::HarnessConfig,
    environment: &config::Environment,
    store: &Arc<Store>,
) -> Result<ServerState, String> {
    let secrets = config::secrets(environment);
    if !configuration.llm.endpoint_configured() {
        tracing::warn!(
            target: "poph_server::turn",
            "turn off: no model endpoint configured: set url_base and model in [llm]"
        );
        return Ok(state);
    }
    let key_name = &configuration.llm.api_key_env;
    let Some(key) = config::llm_key(environment, key_name) else {
        if !state.whatsapp_resolver().all().is_empty() {
            tracing::warn!(
                target: "poph_server::turn",
                %key_name,
                "turn off: the provider key is not set. Received messages stay in the queue and are answered when the server starts with the key"
            );
        }
        return Ok(state);
    };
    let metrics = assembly::Metrics::registered(state.metrics.clone(), &state.registry)?;
    let assembly = assembly::assemble(
        configuration,
        Arc::clone(store),
        assembly::Keys {
            llm: key,
            jev: secrets.typesafe.clone(),
        },
        metrics,
        assembly::ProcessFlows::from_server(&state),
        environment,
    )?;

    for channel in state.whatsapp_resolver().all() {
        let agent = match store.channel_integration(channel.org, channel.integration) {
            Ok(Some(integration)) => integration.agent_id,
            Ok(None) => continue,
            Err(error) => {
                eprintln!(
                    "[warning] could not read the integration of {}: {error}",
                    channel.instance
                );
                continue;
            }
        };
        if let Some(base) = &assembly.base
            && let Err(error) = base.synchronise_agent(channel.org, agent).await
        {
            eprintln!("[warning] could not synchronise the base index: {error}");
        }
        if let Some(catalog) = &assembly.catalog
            && let Err(error) = catalog.synchronise_agent(channel.org, agent).await
        {
            eprintln!("[warning] could not synchronise the product index: {error}");
        }
    }

    let interval = std::time::Duration::from_millis(configuration.turn.dispatch_interval_ms);
    let inbound_quiet = std::time::Duration::from_millis(configuration.turn.inbound_quiet_ms);
    Ok(state
        .with_engine(Arc::clone(&assembly.engine))
        .with_turn(assembly.flow, interval)
        .with_inbound_quiet(inbound_quiet))
}

pub fn run_openapi(args: OpenapiArgs) -> ExitCode {
    let document = poph_server::openapi();
    let text = match serde_json::to_string_pretty(&document) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("could not serialise the OpenAPI: {error}");
            return ExitCode::from(1);
        }
    };
    match args.out {
        Some(path) => {
            if let Some(folder) = path.parent()
                && !folder.as_os_str().is_empty()
                && let Err(error) = std::fs::create_dir_all(folder)
            {
                eprintln!("could not create {}: {error}", folder.display());
                return ExitCode::from(1);
            }
            if let Err(error) = std::fs::write(&path, format!("{text}\n")) {
                eprintln!("could not write {}: {error}", path.display());
                return ExitCode::from(1);
            }
            println!("OpenAPI written to {}", path.display());
        }
        None => println!("{text}"),
    }
    ExitCode::SUCCESS
}

fn check_migration(configuration: &poph_types::HarnessConfig) -> Result<(), String> {
    let target = harness_target_version();
    let path = configuration.harness_db();
    if !path.exists() {
        return Ok(());
    }
    match poph_store::file_version(&path) {
        Ok(Some(version)) if version < target => Err(format!(
            "database {} is at version {version} and the code expects {target}: run `poph migrate` \
             with the server stopped and start it again",
            path.display()
        )),
        Ok(_) => Ok(()),
        Err(error) => Err(format!("could not read the database version: {error}")),
    }
}
