mod actor_profile;
mod agent;
mod assembly;
mod auto_close;
mod avatars;
mod backup;
mod case;
mod category;
mod chat;
mod cluster;
mod config;
mod contacts;
mod department;
mod doctor;
mod file;
mod flow;
mod jev;
mod kb;
mod logs;
mod managed;
mod matrix;
mod matrix_admin;
mod mcp;
mod model;
mod org;
mod product;
mod rag;
mod retention;
mod server;
mod support;
mod token;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, CommandFactory, Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(
    name = "poph",
    version,
    about = "POP Harness: multi-tenant agent engine",
    arg_required_else_help = true
)]
struct Cli {
    #[arg(
        long,
        global = true,
        value_name = "FILE",
        help = "TOML configuration file. Without it, uses POPH_CONFIG or ./poph.toml, if it exists"
    )]
    config: Option<PathBuf>,

    #[arg(
        long,
        global = true,
        value_name = "ORG",
        help = "Context org (UUID v7 id or slug). Required by the commands that touch org data"
    )]
    org: Option<String>,

    #[arg(
        long,
        global = true,
        help = "Works directly on the database, without a server. Required by `org`, `token`, `category`, `department`, `kb` and `file` while server mode does not exist"
    )]
    offline: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Subcommand)]
enum Command {
    #[command(
        about = "Checks the environment: configuration, data folder, databases and required variables"
    )]
    Doctor(DoctorArgs),
    #[command(
        about = "Creates or updates the databases (`harness.db` and `rag.db`). Run it with the server stopped"
    )]
    Migrate(MigrateArgs),
    #[command(
        subcommand,
        about = "Manages the embedding model (`poph model install` downloads and checks the model)"
    )]
    Model(model::ModelAction),
    #[command(
        subcommand,
        about = "Manages agents: identity, model, parameters, handoff and categories"
    )]
    Agent(agent::AgentAction),
    #[command(
        subcommand,
        about = "Manages the agent structured instructions and the composed text"
    )]
    Instructions(agent::InstructionsAction),
    #[command(
        subcommand,
        about = "Manages orgs (tenants): create, list, show, update and delete"
    )]
    Org(org::OrgAction),
    #[command(
        subcommand,
        about = "Imports colleague display names into the actor profiles of an org (one-time backfill)"
    )]
    ActorProfile(actor_profile::ActorProfileAction),
    #[command(
        subcommand,
        about = "Manages the administration tokens of an org (`--org`)"
    )]
    Token(token::TokenAction),
    #[command(
        subcommand,
        about = "Manages the product categories of an org (`--org`)"
    )]
    Category(category::CategoryAction),
    #[command(subcommand, about = "Manages the departments of an org (`--org`)")]
    Department(department::DepartmentAction),
    #[command(
        subcommand,
        about = "Knowledge base: groups, items, agent links and index (HR-17)"
    )]
    Kb(kb::KbAction),
    #[command(
        subcommand,
        about = "Semantic search index: `poph rag reindex` (same command as `poph kb reindex`)"
    )]
    Rag(rag::RagAction),
    #[command(
        subcommand,
        about = "Catalog products: create, list, update, delete and reindex (HR-18)"
    )]
    Product(product::ProductAction),
    #[command(
        subcommand,
        about = "Agent file library: upload, list, show and delete (HR-24)"
    )]
    File(file::FileAction),
    #[command(about = "Chats with an agent from the terminal (streaming; Ctrl-C cancels the turn)")]
    Chat(chat::ChatArgs),
    #[command(
        subcommand,
        about = "Jev (fast decisions): `eval` measures a gate over a labelled set (HR-28)"
    )]
    Jev(jev::JevAction),
    #[command(
        subcommand,
        about = "Org flows: validate, publish, list, show, diff, format and release to agents"
    )]
    Flow(flow::FlowAction),
    #[command(
        subcommand,
        about = "Org cases (one conversation per case): list and show, with the flow executions"
    )]
    Case(case::CaseAction),
    #[command(
        subcommand,
        about = "History retention: deletes what expired (`run`) and shows the configuration (`show`)"
    )]
    Retention(retention::RetentionAction),
    #[command(
        subcommand,
        about = "Automatic close of inactive conversations: `preview` shows what would close now"
    )]
    AutoClose(auto_close::AutoCloseAction),
    #[command(
        subcommand,
        about = "WhatsApp contact avatars: `purge` removes cached entries and files (dry run by default)"
    )]
    Avatars(avatars::AvatarsAction),
    #[command(
        subcommand,
        about = "Contacts: `backfill` loads contacts from existing conversations and `purge` deletes contacts (dry run by default)"
    )]
    Contacts(contacts::ContactsAction),
    #[command(
        subcommand,
        about = "Exports a whole org to a single file and rebuilds it from that file (HR-53)"
    )]
    Backup(backup::BackupAction),
    #[command(
        subcommand,
        about = "Routing between instances: shows and checks `cluster.toml` (HR-50a)"
    )]
    Cluster(cluster::ClusterAction),
    #[command(
        subcommand,
        about = "Matrix module: Application Service registration (`registration`) and, per org (`--offline --org`), `state`, `enable`, `disable` and `space`"
    )]
    Matrix(matrix::MatrixAction),
    #[command(
        subcommand,
        about = "MCP: stdio bridge for stdio-only clients (`stdio`) and catalogue output (`catalogue`)"
    )]
    Mcp(mcp::McpAction),
    #[command(about = "Starts the HTTP server (admin API, `/healthz` and `/metrics`)")]
    Serve(server::ServeArgs),
    #[command(about = "Prints the OpenAPI document (base of the Console TypeScript client)")]
    Openapi(server::OpenapiArgs),
}

#[derive(Debug, Args)]
struct DoctorArgs {
    #[arg(long, help = "JSON output (stable format, without secrets)")]
    json: bool,
}

#[derive(Debug, Args)]
struct MigrateArgs {
    #[arg(
        long,
        help = "JSON output (before/after versions and applied migrations)"
    )]
    json: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let Some(command) = cli.command else {
        let _ = Cli::command().print_help();
        println!();
        return ExitCode::from(2);
    };
    let environment = process_environment();
    match command {
        Command::Doctor(args) => run_doctor(cli.config, &environment, args),
        Command::Migrate(args) => run_migrate(cli.config, &environment, args),
        Command::Model(action) => model::run(cli.config, &environment, action),
        Command::Agent(action) => {
            agent::run_agent(cli.config, &environment, cli.org.as_deref(), action)
        }
        Command::Instructions(action) => {
            agent::run_instructions(cli.config, &environment, cli.org.as_deref(), action)
        }
        Command::Org(action) => org::run(cli.config, &environment, cli.offline, action),
        Command::ActorProfile(action) => {
            actor_profile::run(cli.config, &environment, cli.org.as_deref(), action)
        }
        Command::Token(action) => token::run(
            cli.config,
            &environment,
            cli.offline,
            cli.org.as_deref(),
            action,
        ),
        Command::Category(action) => category::run(
            cli.config,
            &environment,
            cli.offline,
            cli.org.as_deref(),
            action,
        ),
        Command::Department(action) => department::run(
            cli.config,
            &environment,
            cli.offline,
            cli.org.as_deref(),
            action,
        ),
        Command::Jev(action) => jev::run(cli.config, &environment, action),
        Command::Flow(action) => flow::run(cli.config, &environment, cli.org.as_deref(), action),
        Command::Case(action) => case::run(cli.config, &environment, cli.org.as_deref(), action),
        Command::Retention(action) => {
            retention::run(cli.config, &environment, cli.org.as_deref(), action)
        }
        Command::AutoClose(action) => {
            auto_close::run(cli.config, &environment, cli.org.as_deref(), action)
        }
        Command::Avatars(action) => {
            avatars::run(cli.config, &environment, cli.org.as_deref(), action)
        }
        Command::Contacts(action) => {
            contacts::run(cli.config, &environment, cli.org.as_deref(), action)
        }
        Command::Backup(action) => backup::run(cli.config, &environment, cli.offline, action),
        Command::Cluster(action) => cluster::run(cli.config, &environment, action),
        Command::Matrix(action) => matrix::run(
            cli.config,
            &environment,
            cli.offline,
            cli.org.as_deref(),
            action,
        ),
        Command::Mcp(action) => mcp::run(action, &environment),
        Command::Kb(action) => kb::run(
            cli.config,
            &environment,
            cli.offline,
            cli.org.as_deref(),
            action,
        ),
        Command::Rag(action) => rag::run(
            cli.config,
            &environment,
            cli.offline,
            cli.org.as_deref(),
            action,
        ),
        Command::Product(action) => product::run(
            cli.config,
            &environment,
            cli.offline,
            cli.org.as_deref(),
            action,
        ),
        Command::File(action) => file::run(
            cli.config,
            &environment,
            cli.offline,
            cli.org.as_deref(),
            action,
        ),
        Command::Chat(args) => chat::run(cli.config, &environment, cli.org.as_deref(), args),
        Command::Serve(args) => server::run(cli.config, &environment, args),
        Command::Openapi(args) => server::run_openapi(args),
    }
}

fn process_environment() -> config::Environment {
    std::env::vars_os()
        .map(|(key, value)| {
            (
                key.to_string_lossy().into_owned(),
                value.to_string_lossy().into_owned(),
            )
        })
        .collect()
}

fn run_migrate(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    args: MigrateArgs,
) -> ExitCode {
    let folder = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let file = config::resolve_file(flag.as_deref(), environment, &folder);
    let config = match config::load(file.as_deref(), environment) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };

    let reports = match poph_store::migrate_databases(&config.harness_db(), &config.rag_db()) {
        Ok(reports) => reports,
        Err(error) => {
            eprintln!("could not migrate the databases: {error}");
            return ExitCode::from(1);
        }
    };

    if args.json {
        println!("{}", migration_json(&reports));
    } else {
        println!("POP Harness: database migration\n");
        println!("{}", reports.harness.summary());
        println!("{}", reports.rag.summary());
        if reports.already_up_to_date() {
            println!("\nNothing to do: both databases were already up to date.");
        } else {
            println!("\nDatabases ready to use.");
        }
    }
    ExitCode::SUCCESS
}

fn migration_json(reports: &poph_store::MigrationReports) -> String {
    fn database_entry(report: &poph_store::MigrationReport) -> serde_json::Value {
        serde_json::json!({
            "banco": report.database,
            "caminho": report.path.display().to_string(),
            "version_before": report.version_before,
            "version_after": report.version_after,
            "aplicadas": report.applied.iter().map(|m| serde_json::json!({
                "versao": m.version,
                "nome": m.name,
            })).collect::<Vec<_>>(),
        })
    }
    let value = serde_json::json!({
        "report_version": 1,
        "harness": database_entry(&reports.harness),
        "rag": database_entry(&reports.rag),
        "ja_estava_em_dia": reports.already_up_to_date(),
    });
    serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
}

fn run_doctor(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    args: DoctorArgs,
) -> ExitCode {
    let folder = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let file = config::resolve_file(flag.as_deref(), environment, &folder);
    let loaded = config::load(file.as_deref(), environment);

    let log = loaded
        .as_ref()
        .map(|config| config.log.clone())
        .unwrap_or_default();
    if let Err(error) = logs::start(
        &log,
        environment.get(logs::VAR_RUST_LOG).map(String::as_str),
    ) {
        eprintln!("{error}");
        return ExitCode::from(1);
    }

    let secrets = config::secrets(environment);
    let key_name = loaded
        .as_ref()
        .map(|config| config.llm.api_key_env.clone())
        .unwrap_or_else(|_| config::VAR_LLM_KEY_DEFAULT.to_owned());
    let llm_key = config::llm_key(environment, &key_name);
    let agents_by_provider = loaded
        .as_ref()
        .ok()
        .and_then(|config| poph_store::agents_by_provider_at(&config.harness_db()).ok());
    let report = doctor::generate(doctor::Input {
        config: loaded.as_ref(),
        file: file.as_deref(),
        secrets: &secrets,
        llm_key: llm_key.as_ref(),
        environment: Some(environment),
        agents_by_provider: agents_by_provider.as_deref(),
    });

    if args.json {
        println!("{}", report.json());
    } else {
        print!("{}", report.text());
    }

    if report.has_error() {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}
