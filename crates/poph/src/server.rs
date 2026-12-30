use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use clap::Args;
use poph_server::instance_settings::{InstanceSettings, ModelSettingsInput};
use poph_server::{CipherKey, ServerState};
use poph_store::Store;
use poph_store::harness_target_version;
use poph_types::HarnessConfig;
use tokio::sync::watch;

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

struct BuildInputs<'a> {
    configuration: &'a HarnessConfig,
    environment: &'a config::Environment,
    store: &'a Arc<Store>,
    cluster: poph_server::cluster::LiveCluster,
    cipher_key: Option<CipherKey>,
    settings: Option<InstanceSettings>,
}

async fn build_ready(
    inputs: BuildInputs<'_>,
) -> Result<(tokio::net::TcpListener, ServerState), String> {
    let secrets = config::secrets(inputs.environment);
    let evolution_runtime = match (
        inputs.configuration.evolution.as_ref(),
        secrets.evolution.clone(),
    ) {
        (Some(evolution), Some(key)) => Some(
            poph_server::evolution::EvolutionRuntime::new(evolution.url_base.clone(), key)
                .map_err(|error| format!("Evolution environment: {error}"))?,
        ),
        _ => None,
    };
    let channels = poph_server::evolution::channels_from_config(
        inputs.configuration,
        secrets.evolution.clone(),
        &|name: &str| {
            inputs
                .environment
                .get(name)
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        },
    )
    .map_err(|error| format!("Evolution instances: {error}"))?;
    let state = ServerState::new(Arc::clone(inputs.store), inputs.configuration.clone())?;
    let state = state
        .with_evolution_channels(channels)
        .with_cluster(inputs.cluster);
    let state = match inputs.cipher_key {
        Some(key) => state.with_encryption_key(Some(key)),
        None => state,
    };
    let state = match evolution_runtime {
        Some(runtime) => state.with_evolution_runtime(runtime),
        None => state,
    };
    let state = match inputs.settings {
        Some(settings) => state.with_instance_settings(settings),
        None => state,
    };
    let state = wire_turn(
        state,
        inputs.configuration,
        inputs.environment,
        inputs.store,
    )
    .await?;
    let address = std::net::SocketAddr::new(
        inputs.configuration.server.address,
        inputs.configuration.server.port,
    );
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .map_err(|error| format!("could not open {address}: {error}"))?;
    let _ = poph_server::update_check::start(&state);
    Ok((listener, state))
}

fn spawn_stop_watcher(stop_on_stdin_eof: bool) -> watch::Receiver<bool> {
    let (sender, receiver) = watch::channel(false);
    tokio::spawn(async move {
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
        let _ = sender.send(true);
    });
    receiver
}

pub fn run(flag: Option<PathBuf>, environment: &config::Environment, args: ServeArgs) -> ExitCode {
    let folder = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let file = config::resolve_file(flag.as_deref(), environment, &folder);
    let managed_requested = args.managed;
    let loaded = if managed_requested {
        config::load_managed_base(file.as_deref(), environment)
    } else {
        config::load(file.as_deref(), environment)
    };
    let mut configuration = match loaded {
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
    let managed = if managed_requested {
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
    let address_only = args.address_only;
    let stop_on_stdin_eof = args.stop_on_stdin_eof;
    if let Some(prepared) = managed {
        let overrides = match config::llm_overrides(file.as_deref(), environment) {
            Ok(overrides) => overrides,
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::from(1);
            }
        };
        let cipher_key = prepared.cipher_key.clone();
        let settings = match InstanceSettings::new(
            configuration.data.directory.clone(),
            cipher_key.clone(),
            configuration.clone(),
            overrides,
            environment.clone(),
        ) {
            Ok(settings) => settings,
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::from(1);
            }
        };
        let exit = runtime.block_on(async move {
            let _lock = prepared;
            serve_managed(
                address_only,
                stop_on_stdin_eof,
                configuration,
                environment.clone(),
                cluster,
                cipher_key,
                settings,
            )
            .await
        });
        return exit;
    }
    runtime.block_on(serve_once(
        address_only,
        stop_on_stdin_eof,
        &configuration,
        environment,
        cluster,
        None,
    ))
}

async fn serve_once(
    address_only: bool,
    stop_on_stdin_eof: bool,
    configuration: &HarnessConfig,
    environment: &config::Environment,
    cluster: poph_server::cluster::LiveCluster,
    cipher_key: Option<CipherKey>,
) -> ExitCode {
    let store = match Store::open(configuration) {
        Ok(store) => Arc::new(store),
        Err(error) => {
            eprintln!("could not open the database: {error}");
            return ExitCode::from(1);
        }
    };
    let (listener, state) = match build_ready(BuildInputs {
        configuration,
        environment,
        store: &store,
        cluster,
        cipher_key,
        settings: None,
    })
    .await
    {
        Ok(ready) => ready,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };
    let address = listener.local_addr().unwrap_or_else(|_| {
        std::net::SocketAddr::new(configuration.server.address, configuration.server.port)
    });
    print_banner(address, address_only);
    tracing::info!(target: "poph::server", %address, "server is up");
    let mut stop_watch = spawn_stop_watcher(stop_on_stdin_eof);
    let shutdown = async move {
        let _ = stop_watch.wait_for(|stop| *stop).await;
    };
    match poph_server::serve_at(listener, state, shutdown).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("the server stopped with an error: {error}");
            ExitCode::from(1)
        }
    }
}

async fn serve_managed(
    address_only: bool,
    stop_on_stdin_eof: bool,
    base_configuration: HarnessConfig,
    environment: config::Environment,
    cluster: poph_server::cluster::LiveCluster,
    cipher_key: CipherKey,
    settings: InstanceSettings,
) -> ExitCode {
    let store = match Store::open(&base_configuration) {
        Ok(store) => Arc::new(store),
        Err(error) => {
            eprintln!("could not open the database: {error}");
            return ExitCode::from(1);
        }
    };
    #[cfg(debug_assertions)]
    spawn_control_file(&settings, &environment);
    let initial = match start_from_saved(
        &store,
        &cluster,
        &cipher_key,
        &settings,
        settings.saved_model().as_ref(),
    )
    .await
    {
        Ok(ready) => ready,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };
    let mut current = Some(initial);
    let mut served_generation = 0u64;
    let stop_watch = spawn_stop_watcher(stop_on_stdin_eof);
    if let Some((listener, _, _)) = &current {
        print_banner(
            listener.local_addr().unwrap_or_else(|_| {
                std::net::SocketAddr::new(
                    base_configuration.server.address,
                    base_configuration.server.port,
                )
            }),
            address_only,
        );
    }
    loop {
        if *stop_watch.borrow() {
            return ExitCode::SUCCESS;
        }
        let (listener, state, recovered) = current.take().expect("server instance ready");
        let address = listener.local_addr().unwrap_or_else(|_| {
            std::net::SocketAddr::new(
                base_configuration.server.address,
                base_configuration.server.port,
            )
        });
        tracing::info!(
            target: "poph::server",
            %address,
            generation = served_generation,
            "server is up"
        );
        let reason = Arc::new(Mutex::new(StopReason::Stop));
        let reason_future = Arc::clone(&reason);
        let mut stop_receiver = stop_watch.clone();
        let reload_future = settings.wait_for_reload(served_generation);
        let shutdown = async move {
            tokio::select! {
                _ = async move {
                    let _ = stop_receiver.wait_for(|stop| *stop).await;
                } => {
                    *reason_future.lock().unwrap_or_else(|poison| poison.into_inner()) = StopReason::Stop;
                }
                _ = reload_future => {
                    *reason_future.lock().unwrap_or_else(|poison| poison.into_inner()) = StopReason::Reload;
                }
            }
        };
        if let Err(error) =
            poph_server::serve_at_recovered(listener, state, shutdown, recovered).await
        {
            eprintln!("the server stopped with an error: {error}");
            return ExitCode::from(1);
        }
        if *stop_watch.borrow() {
            return ExitCode::SUCCESS;
        }
        let stopped_for = *reason.lock().unwrap_or_else(|poison| poison.into_inner());
        if stopped_for == StopReason::Stop {
            return ExitCode::SUCCESS;
        }
        let Some(pending) = settings.pending_reload() else {
            let saved = settings.saved_model();
            match start_from_saved(&store, &cluster, &cipher_key, &settings, saved.as_ref()).await {
                Ok(ready) => {
                    current = Some(ready);
                    continue;
                }
                Err(error) => {
                    eprintln!("could not restart the server: {error}");
                    return ExitCode::from(1);
                }
            }
        };
        let started = start_from_saved(
            &store,
            &cluster,
            &cipher_key,
            &settings,
            Some(&pending.candidate),
        )
        .await;
        match started {
            Ok((listener, state, recovered)) => match settings.confirm_reload(pending.generation) {
                Ok(()) => {
                    served_generation = pending.generation;
                    tracing::info!(
                        target: "poph::server",
                        generation = pending.generation,
                        "instance settings applied; server restarted"
                    );
                    current = Some((listener, state, recovered));
                }
                Err(error) => {
                    drop(listener);
                    drop(state);
                    drop(recovered);
                    let reason = format!("could not save managed settings: {error}");
                    match rollback_and_restart(
                        &settings,
                        &store,
                        &cluster,
                        &cipher_key,
                        pending.generation,
                        &reason,
                    )
                    .await
                    {
                        Ok(ready) => {
                            served_generation = pending.generation;
                            current = Some(ready);
                        }
                        Err(fatal) => {
                            eprintln!("could not restore the previous instance settings: {fatal}");
                            return ExitCode::from(1);
                        }
                    }
                }
            },
            Err(error) => {
                match rollback_and_restart(
                    &settings,
                    &store,
                    &cluster,
                    &cipher_key,
                    pending.generation,
                    &error,
                )
                .await
                {
                    Ok(ready) => {
                        served_generation = pending.generation;
                        current = Some(ready);
                    }
                    Err(fatal) => {
                        eprintln!("could not restore the previous instance settings: {fatal}");
                        return ExitCode::from(1);
                    }
                }
            }
        }
    }
}

async fn start_from_saved(
    store: &Arc<Store>,
    cluster: &poph_server::cluster::LiveCluster,
    cipher_key: &CipherKey,
    settings: &InstanceSettings,
    saved: Option<&poph_server::instance_settings::SavedModel>,
) -> Result<
    (
        tokio::net::TcpListener,
        ServerState,
        poph_server::RecoveredTurns,
    ),
    String,
> {
    let resolved = settings.resolve(saved)?;
    let (listener, state) = build_ready(BuildInputs {
        configuration: &resolved.config,
        environment: &resolved.environment,
        store,
        cluster: cluster.clone(),
        cipher_key: Some(cipher_key.clone()),
        settings: Some(settings.clone()),
    })
    .await?;
    let recovered = poph_server::recover_before_serve(&state)
        .map_err(|error| format!("startup recovery: {error}"))?;
    Ok((listener, state, recovered))
}

async fn rollback_and_restart(
    settings: &InstanceSettings,
    store: &Arc<Store>,
    cluster: &poph_server::cluster::LiveCluster,
    cipher_key: &CipherKey,
    generation: u64,
    reason: &str,
) -> Result<
    (
        tokio::net::TcpListener,
        ServerState,
        poph_server::RecoveredTurns,
    ),
    String,
> {
    settings.rollback_reload(generation, reason);
    let safe_reason = settings
        .view()
        .last_reload
        .and_then(|status| status.reason)
        .unwrap_or_else(|| "unknown configuration error".to_owned());
    tracing::warn!(
        target: "poph::server",
        generation,
        reason = %safe_reason,
        "instance settings rejected; previous settings restored"
    );
    let previous = settings.saved_model();
    start_from_saved(store, cluster, cipher_key, settings, previous.as_ref()).await
}

fn print_banner(address: std::net::SocketAddr, address_only: bool) {
    if address_only {
        println!("{address}");
    } else {
        println!("POP Harness: server at http://{address}");
        println!("  API:      /admin/v1  (Bearer; OpenAPI em /admin/v1/openapi.json)");
        println!("  Health:   /healthz");
        println!("  Metrics:  /metrics");
        println!("\nCtrl-C stops it.");
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StopReason {
    Stop,
    Reload,
}

#[cfg(debug_assertions)]
#[derive(serde::Deserialize)]
struct ControlCommand {
    url_base: String,
    model: String,
    #[serde(default)]
    api_key: Option<String>,
}

#[cfg(debug_assertions)]
fn spawn_control_file(settings: &InstanceSettings, environment: &config::Environment) {
    let Some(path) = environment
        .get("POPH_INSTANCE_CONTROL_FILE")
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
    else {
        return;
    };
    let settings = settings.clone();
    tokio::spawn(async move {
        let path = PathBuf::from(path);
        let mut last: Option<String> = None;
        loop {
            if let Ok(text) = std::fs::read_to_string(&path)
                && last.as_deref() != Some(text.as_str())
            {
                last = Some(text.clone());
                match serde_json::from_str::<ControlCommand>(&text) {
                    Ok(command) => {
                        let input = ModelSettingsInput {
                            url_base: command.url_base,
                            model: command.model,
                            api_key: command.api_key.map(poph_types::Secret::new),
                        };
                        match settings.save_model(input) {
                            Ok(generation) => tracing::info!(
                                target: "poph::server",
                                generation,
                                "instance settings save requested"
                            ),
                            Err(error) => tracing::warn!(
                                target: "poph::server",
                                reason = %error,
                                "instance settings save refused"
                            ),
                        }
                    }
                    Err(error) => tracing::warn!(
                        target: "poph::server",
                        reason = %error,
                        "instance settings control file is not valid"
                    ),
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
    });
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
