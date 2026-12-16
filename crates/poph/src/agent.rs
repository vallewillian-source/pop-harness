use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Subcommand};
use poph_agent::compose_secure_instructions;
use poph_agent::composer::effective_instructions_text;
use poph_store::{Agent, AgentChange, Instructions, NewAgent, Page, Status, Store};
use poph_types::{
    AgentId, DepartmentId, HarnessConfig, OrgId, ProductCategoryId, StructuredInstructions,
};
use serde_json::{Value, json};

use crate::config;

#[derive(Debug, Subcommand)]
pub enum AgentAction {
    #[command(about = "Creates the agent in the org")]
    Create(CreateAgent),
    #[command(about = "Lists the org agents (paged by id)")]
    List(ListAgents),
    #[command(about = "Shows an agent, its categories and the composed instructions text")]
    Show(AgentReference),
    #[command(about = "Updates an agent with `If-Match`; also sets the product categories")]
    Update(UpdateAgent),
    #[command(about = "Deletes an agent (instructions, links and conversations go with it)")]
    Delete(AgentReference),
}

#[derive(Debug, Subcommand)]
pub enum InstructionsAction {
    #[command(about = "Writes the agent instructions (the agent cannot have instructions yet)")]
    Create(WriteInstructions),
    #[command(about = "Updates the existing instructions with `If-Match`")]
    Update(WriteInstructions),
    #[command(about = "Shows the structured JSON and the composed text")]
    Show(AgentReference),
    #[command(about = "Deletes the agent instructions")]
    Delete(AgentReference),
    #[command(
        about = "Lists the org instructions (one record per agent that already has instructions)"
    )]
    List(ListInstructions),
}

#[derive(Debug, Args)]
pub struct AgentReference {
    #[arg(
        id = "agente",
        value_name = "AGENT",
        help = "Agent id (UUID v7) or slug"
    )]
    pub agent: String,

    #[arg(long, help = "JSON output (stable format)")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct CreateAgent {
    #[arg(long, help = "Display name (3 to 120 characters)")]
    pub name: String,

    #[arg(
        long,
        help = "Unique slug in the org (`^[a-z0-9-]{3,64}$`). Without it, it is derived from the name"
    )]
    pub slug: Option<String>,

    #[arg(long, default_value = "", help = "Short description")]
    pub description: String,

    #[arg(
        long = "type",
        default_value = "custom",
        id = "tipo",
        value_name = "TYPE",
        help = "Type: `custom` (default) or `standard` (parity with POP Atende)"
    )]
    pub kind: String,

    #[arg(
        long,
        default_value = "generic",
        help = "POP Atende category (metadata; `generic` by default)"
    )]
    pub category: String,

    #[arg(long, help = "Default department (id): where new conversations enter")]
    pub department: Option<DepartmentId>,

    #[arg(long, help = "Human department of gate G4")]
    pub handoff_department: Option<DepartmentId>,

    #[arg(
        long,
        default_value = "",
        help = "LLM provider (empty = the instance [llm] default)"
    )]
    pub provider: String,

    #[arg(
        long,
        default_value = "",
        help = "LLM model (per agent; empty = the instance [llm] default)"
    )]
    pub model: String,

    #[arg(
        long,
        help = "LLM temperature (without a value, uses the provider default)"
    )]
    pub temperature: Option<f64>,

    #[arg(
        long,
        help = "Output token cap (without a value, uses the configuration default)"
    )]
    pub max_output_tokens: Option<i64>,

    #[arg(long, default_value_t = 64_000, help = "Context budget in tokens")]
    pub max_context_tokens: u32,

    #[arg(long, default_value_t = 4, help = "Maximum tool rounds per turn")]
    pub max_tool_rounds: u32,

    #[arg(long, default_value_t = 10, help = "Maximum tool calls per message")]
    pub max_tool_calls: u32,

    #[arg(long, default_value_t = 3, help = "How many snippets RAG returns")]
    pub rag_top_k: u32,

    #[arg(
        long,
        default_value_t = 0.0,
        help = "Minimum RAG relevance cutoff (0 to 1)"
    )]
    pub rag_min_score: f64,

    #[arg(long, help = "JSON output (stable format)")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ListAgents {
    #[arg(
        long,
        default_value_t = 50,
        help = "How many agents to fetch (1 to 200)"
    )]
    pub limit: u32,

    #[arg(long, help = "Only the agents that can open a turn (`active`)")]
    pub only_active: bool,

    #[arg(long, help = "JSON output (stable format)")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct UpdateAgent {
    #[arg(
        id = "agente",
        value_name = "AGENT",
        help = "Agent id (UUID v7) or slug"
    )]
    pub agent: String,

    #[arg(long, help = "Version read (`If-Match`). Required")]
    pub if_match: u64,

    #[arg(long, help = "New name")]
    pub name: Option<String>,

    #[arg(long, help = "New description")]
    pub description: Option<String>,

    #[arg(
        long,
        help = "New status: `active`, `inactive` or `archived` (D-05: only `active` opens a turn)"
    )]
    pub status: Option<String>,

    #[arg(long, help = "New default department (id)")]
    pub department: Option<DepartmentId>,

    #[arg(
        long,
        help = "Enables/disables the G1 transfer gate (`--handoff true|false`)"
    )]
    pub handoff: Option<bool>,

    #[arg(long, help = "New human department of gate G4 (id)")]
    pub handoff_department: Option<DepartmentId>,

    #[arg(long, help = "New LLM provider")]
    pub provider: Option<String>,

    #[arg(long, help = "New LLM model")]
    pub model: Option<String>,

    #[arg(long, help = "New temperature")]
    pub temperature: Option<f64>,

    #[arg(long, help = "New output token cap")]
    pub max_output_tokens: Option<i64>,

    #[arg(long, help = "New context budget in tokens")]
    pub max_context_tokens: Option<u32>,

    #[arg(long, help = "New maximum tool rounds")]
    pub max_tool_rounds: Option<u32>,

    #[arg(long, help = "New maximum tool calls per message")]
    pub max_tool_calls: Option<u32>,

    #[arg(long, help = "New RAG top-k")]
    pub rag_top_k: Option<u32>,

    #[arg(long, help = "New RAG minimum cutoff")]
    pub rag_min_score: Option<f64>,

    #[arg(long, help = "Agent Jev flags (JSON)")]
    pub jev_json: Option<String>,

    #[arg(
        long = "category-id",
        id = "categorias",
        value_name = "CATEGORIES",
        help = "Replaces the agent product categories (repeat the option; without it, nothing changes)"
    )]
    pub categories: Option<Vec<ProductCategoryId>>,

    #[arg(long, help = "JSON output (stable format)")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct WriteInstructions {
    #[arg(
        id = "agente",
        value_name = "AGENT",
        help = "Agent id (UUID v7) or slug"
    )]
    pub agent: String,

    #[arg(
        long,
        help = "Instruction version read (`If-Match`). Required in `update`"
    )]
    pub if_match: Option<u64>,

    #[arg(
        long,
        value_name = "FILE",
        conflicts_with = "markdown_file",
        help = "JSON file with the `StructuredInstructions`. The text is recomposed by the composer"
    )]
    pub file: Option<PathBuf>,

    #[arg(
        long,
        value_name = "FILE",
        help = "Markdown file with the hand-edited prompt. No recomposition (`derived_from_json = 0`)"
    )]
    pub markdown_file: Option<PathBuf>,

    #[arg(long, help = "JSON output (stable format)")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ListInstructions {
    #[arg(
        long,
        default_value_t = 50,
        help = "How many records to fetch (1 to 200)"
    )]
    pub limit: u32,

    #[arg(long, help = "JSON output (stable format)")]
    pub json: bool,
}

pub fn run_agent(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    org: Option<&str>,
    action: AgentAction,
) -> ExitCode {
    match action {
        AgentAction::Create(args) => {
            let (store, org, configuration) = match open(flag, environment, org) {
                Ok(pair) => pair,
                Err(error) => return failure(&error),
            };
            create(&store, org, &configuration, args)
        }
        AgentAction::List(args) => {
            let (store, org, _) = match open(flag, environment, org) {
                Ok(pair) => pair,
                Err(error) => return failure(&error),
            };
            list(&store, org, args)
        }
        AgentAction::Show(args) => {
            let (store, org, _) = match open(flag, environment, org) {
                Ok(pair) => pair,
                Err(error) => return failure(&error),
            };
            show(&store, org, args)
        }
        AgentAction::Update(args) => {
            let (store, org, configuration) = match open(flag, environment, org) {
                Ok(pair) => pair,
                Err(error) => return failure(&error),
            };
            update(&store, org, &configuration, args)
        }
        AgentAction::Delete(args) => {
            let (store, org, _) = match open(flag, environment, org) {
                Ok(pair) => pair,
                Err(error) => return failure(&error),
            };
            delete(&store, org, args)
        }
    }
}

pub fn run_instructions(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    org: Option<&str>,
    action: InstructionsAction,
) -> ExitCode {
    let (store, org, configuration) = match open(flag, environment, org) {
        Ok(pair) => pair,
        Err(error) => return failure(&error),
    };
    match action {
        InstructionsAction::Create(args) => {
            write_instructions(&store, org, &configuration, args, 0)
        }
        InstructionsAction::Update(args) => {
            let Some(expected) = args.if_match else {
                return failure("pass --if-match with the instruction version read");
            };
            write_instructions(&store, org, &configuration, args, expected)
        }
        InstructionsAction::Show(args) => show_instructions(&store, org, args),
        InstructionsAction::Delete(args) => delete_instructions(&store, org, args),
        InstructionsAction::List(args) => list_instructions(&store, org, args),
    }
}

fn create(store: &Store, org: OrgId, configuration: &HarnessConfig, args: CreateAgent) -> ExitCode {
    if args.name.trim().len() < 3 {
        return failure("the agent name needs at least 3 characters");
    }
    if args.kind != "custom" && args.kind != "standard" {
        return failure("--type accepts `custom` or `standard`");
    }
    if let Err(error) = configuration.validate_provider_choice(&args.provider) {
        return failure(format!("--provider: {error}"));
    }
    let slug = match args.slug.clone() {
        Some(slug) => slug,
        None => derive_slug(&args.name),
    };
    if !is_valid_slug(&slug) {
        return failure(format!(
            "invalid slug `{slug}`: use 3 to 64 characters of a-z, 0-9 and `-`"
        ));
    }
    let new = NewAgent {
        name: args.name,
        slug,
        description: args.description,
        kind: "customer".to_owned(),
        agent_type: args.kind,
        category: args.category,
        default_department: args.department,
        provider: args.provider,
        model: args.model,
        temperature: args.temperature,
        max_output_tokens: args.max_output_tokens,
        max_context_tokens: args.max_context_tokens,
        max_tool_rounds: args.max_tool_rounds,
        max_tools_per_message: args.max_tool_calls,
        rag_top_k: args.rag_top_k,
        rag_cutoff: args.rag_min_score,
    };
    match store.agents().create(org, new) {
        Ok(agent) => {
            if args.handoff_department.is_some() {
                let change = AgentChange {
                    handoff_active: Some(true),
                    handoff_department: args.handoff_department,
                    ..AgentChange::default()
                };
                match store.agents().update(org, agent.id, agent.version, change) {
                    Ok(agent) => return agent_success(&agent, args.json, "agent created"),
                    Err(error) => {
                        return failure(format!("agent created, but the handoff failed: {error}"));
                    }
                }
            }
            agent_success(&agent, args.json, "agent created")
        }
        Err(error) => failure(format!("could not create the agent: {error}")),
    }
}

fn list(store: &Store, org: OrgId, args: ListAgents) -> ExitCode {
    let agents = if args.only_active {
        store.agents().list_active(org)
    } else {
        store.agents().list(org, Page::with_limit(args.limit))
    };
    match agents {
        Ok(agents) => {
            if args.json {
                let items: Vec<Value> = agents.iter().map(agent_json).collect();
                print_json(&json!({
                    "report_version": 1,
                    "org_id": org.to_string(),
                    "total": items.len(),
                    "agentes": items,
                }));
            } else if agents.is_empty() {
                println!("No agent in the org.");
            } else {
                for agent in &agents {
                    println!("{}", summary_line(agent));
                }
                println!("\n{} agents.", agents.len());
            }
            ExitCode::SUCCESS
        }
        Err(error) => failure(format!("could not list the agents: {error}")),
    }
}

fn show(store: &Store, org: OrgId, args: AgentReference) -> ExitCode {
    let agent = match resolve_agent(store, org, &args.agent) {
        Ok(agent) => agent,
        Err(error) => return failure(error),
    };
    let categories = match store.agents().categories(org, agent.id) {
        Ok(categories) => categories,
        Err(error) => return failure(format!("could not read the categories: {error}")),
    };
    let instructions = store.instructions().get(org, agent.id).ok();

    if args.json {
        let mut value = agent_json(&agent);
        if let Value::Object(map) = &mut value {
            map.insert(
                "product_category_ids".to_owned(),
                json!(
                    categories
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                ),
            );
            map.insert(
                "instructions".to_owned(),
                instructions
                    .as_ref()
                    .map(instructions_json)
                    .unwrap_or(Value::Null),
            );
        }
        print_json(&json!({
            "report_version": 1,
            "org_id": org.to_string(),
            "agent": value,
        }));
        return ExitCode::SUCCESS;
    }

    print!("{}", agent_text(&agent, &categories));
    match instructions {
        Some(instructions) => {
            println!(
                "\ninstructions (version {}, derived from JSON: {})",
                instructions.version, instructions.derived_from_json
            );
            let markdown = effective_instructions_text(&instructions);
            if markdown.is_empty() {
                println!("(empty composed text)");
            } else {
                println!("\n{markdown}");
            }
        }
        None => println!("\nno instructions written (use `poph instructions create`)."),
    }
    ExitCode::SUCCESS
}

fn update(store: &Store, org: OrgId, configuration: &HarnessConfig, args: UpdateAgent) -> ExitCode {
    let agent = match resolve_agent(store, org, &args.agent) {
        Ok(agent) => agent,
        Err(error) => return failure(error),
    };
    let status = match args.status.as_deref() {
        Some(text) => match Status::from_text(text) {
            Ok(status) => Some(status),
            Err(error) => return failure(format!("invalid --status: {error}")),
        },
        None => None,
    };
    if let Some(text) = &args.jev_json
        && serde_json::from_str::<Value>(text).is_err()
    {
        return failure("--jev-json must be valid JSON");
    }
    if let Some(choice) = args.provider.as_deref()
        && let Err(error) = configuration.validate_provider_choice(choice)
    {
        return failure(format!("--provider: {error}"));
    }
    let has_categories = args.categories.is_some();
    let has_change = args.name.is_some()
        || args.description.is_some()
        || args.status.is_some()
        || args.department.is_some()
        || args.handoff.is_some()
        || args.handoff_department.is_some()
        || args.provider.is_some()
        || args.model.is_some()
        || args.temperature.is_some()
        || args.max_output_tokens.is_some()
        || args.max_context_tokens.is_some()
        || args.max_tool_rounds.is_some()
        || args.max_tool_calls.is_some()
        || args.rag_top_k.is_some()
        || args.rag_min_score.is_some()
        || args.jev_json.is_some();
    let change = AgentChange {
        name: args.name,
        description: args.description,
        status,
        default_department: args.department,
        handoff_active: args.handoff,
        handoff_department: args.handoff_department,
        provider: args.provider,
        model: args.model,
        temperature: args.temperature,
        max_output_tokens: args.max_output_tokens,
        max_context_tokens: args.max_context_tokens,
        max_tool_rounds: args.max_tool_rounds,
        max_tools_per_message: args.max_tool_calls,
        rag_top_k: args.rag_top_k,
        rag_cutoff: args.rag_min_score,
        jev_json: args.jev_json,
        avatar_border_color: None,
    };
    let mut current = agent;
    if has_change {
        current = match store
            .agents()
            .update(org, current.id, args.if_match, change)
        {
            Ok(current) => current,
            Err(error) => return failure(format!("could not update the agent: {error}")),
        };
    }
    if let Some(categories) = args.categories {
        current =
            match store
                .agents()
                .define_categories(org, current.id, current.version, &categories)
            {
                Ok(current) => current,
                Err(error) => {
                    return failure(format!("could not set the categories: {error}"));
                }
            };
    }
    if !has_change && !has_categories {
        return failure("nothing to change: pass at least one field");
    }
    agent_success(&current, args.json, "agent updated")
}

fn delete(store: &Store, org: OrgId, args: AgentReference) -> ExitCode {
    let agent = match resolve_agent(store, org, &args.agent) {
        Ok(agent) => agent,
        Err(error) => return failure(error),
    };
    match store.agents().delete(org, agent.id) {
        Ok(()) => {
            if args.json {
                print_json(&json!({
                    "report_version": 1,
                    "removido": true,
                    "agent_id": agent.id.to_string(),
                }));
            } else {
                println!("agent {} deleted", agent.id);
            }
            ExitCode::SUCCESS
        }
        Err(error) => failure(format!("could not delete the agent: {error}")),
    }
}

fn write_instructions(
    store: &Store,
    org: OrgId,
    configuration: &HarnessConfig,
    args: WriteInstructions,
    expected: u64,
) -> ExitCode {
    let agent = match resolve_agent(store, org, &args.agent) {
        Ok(agent) => agent,
        Err(error) => return failure(error),
    };
    let (structured, markdown, derived) = match (&args.file, &args.markdown_file) {
        (Some(file), None) => {
            let text = match std::fs::read_to_string(file) {
                Ok(text) => text,
                Err(error) => {
                    return failure(format!("could not read {}: {error}", file.display()));
                }
            };
            let data = match StructuredInstructions::from_tolerant_json(&text) {
                Ok(data) => data,
                Err(error) => return failure(format!("invalid instructions JSON: {error}")),
            };
            if let Err(error) = configuration.validate_agent_instructions(org, &data) {
                return failure(error.to_string());
            }
            let markdown = compose_secure_instructions(&data);
            (data.to_json(), markdown, true)
        }
        (None, Some(file)) => {
            let markdown = match std::fs::read_to_string(file) {
                Ok(text) => text,
                Err(error) => {
                    return failure(format!("could not read {}: {error}", file.display()));
                }
            };
            let structured = store
                .instructions()
                .get(org, agent.id)
                .map(|instructions| instructions.structured_json)
                .unwrap_or_else(|_| "{}".to_owned());
            (structured, markdown, false)
        }
        (Some(_), Some(_)) => {
            return failure(
                "use --file (structured JSON) or --markdown-file (manual prompt), not both",
            );
        }
        (None, None) => {
            return failure(
                "pass --file with the structured JSON or --markdown-file with the manual prompt",
            );
        }
    };

    match store
        .instructions()
        .save(org, agent.id, expected, &structured, &markdown, derived)
    {
        Ok(instructions) => {
            if args.json {
                print_json(&json!({
                    "report_version": 1,
                    "instructions": instructions_json(&instructions),
                }));
            } else {
                println!(
                    "instructions written: agent {} · version {} · derived from JSON: {}",
                    agent.id, instructions.version, instructions.derived_from_json
                );
                println!("\n{}", instructions.markdown);
            }
            ExitCode::SUCCESS
        }
        Err(error) => failure(format!("could not write the instructions: {error}")),
    }
}

fn show_instructions(store: &Store, org: OrgId, args: AgentReference) -> ExitCode {
    let agent = match resolve_agent(store, org, &args.agent) {
        Ok(agent) => agent,
        Err(error) => return failure(error),
    };
    match store.instructions().get(org, agent.id) {
        Ok(instructions) => {
            if args.json {
                print_json(&json!({
                    "report_version": 1,
                    "instructions": instructions_json(&instructions),
                }));
            } else {
                println!(
                    "agent {} · version {} · derived from JSON: {}",
                    agent.id, instructions.version, instructions.derived_from_json
                );
                println!(
                    "\nstructured:\n{}",
                    format_structured_json(&instructions.structured_json)
                );
                println!(
                    "\nmarkdown:\n{}",
                    effective_instructions_text(&instructions)
                );
            }
            ExitCode::SUCCESS
        }
        Err(error) => failure(format!("could not read the instructions: {error}")),
    }
}

fn delete_instructions(store: &Store, org: OrgId, args: AgentReference) -> ExitCode {
    let agent = match resolve_agent(store, org, &args.agent) {
        Ok(agent) => agent,
        Err(error) => return failure(error),
    };
    match store.instructions().delete(org, agent.id) {
        Ok(()) => {
            if args.json {
                print_json(&json!({
                    "report_version": 1,
                    "removido": true,
                    "agent_id": agent.id.to_string(),
                }));
            } else {
                println!("instructions of agent {} deleted", agent.id);
            }
            ExitCode::SUCCESS
        }
        Err(error) => failure(format!("could not delete the instructions: {error}")),
    }
}

fn list_instructions(store: &Store, org: OrgId, args: ListInstructions) -> ExitCode {
    match store.instructions().list(org, Page::with_limit(args.limit)) {
        Ok(instructions) => {
            if args.json {
                let items: Vec<Value> = instructions.iter().map(instructions_json).collect();
                print_json(&json!({
                    "report_version": 1,
                    "org_id": org.to_string(),
                    "total": items.len(),
                    "instructions": items,
                }));
            } else if instructions.is_empty() {
                println!("No instructions written in the org.");
            } else {
                for item in &instructions {
                    println!(
                        "{} · version {} · derived from JSON: {}",
                        item.agent_id, item.version, item.derived_from_json
                    );
                }
                println!("\n{} records.", instructions.len());
            }
            ExitCode::SUCCESS
        }
        Err(error) => failure(format!("could not list the instructions: {error}")),
    }
}

fn open(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    org: Option<&str>,
) -> Result<(Store, OrgId, HarnessConfig), String> {
    let Some(org_text) = org else {
        return Err("pass --org with the org id (UUID v7) or slug".to_owned());
    };
    let folder = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let file = config::resolve_file(flag.as_deref(), environment, &folder);
    let configuration = config::load(file.as_deref(), environment)
        .map_err(|error| format!("invalid configuration: {error}"))?;
    let store = Store::open(&configuration)
        .map_err(|error| format!("could not open the database: {error}"))?;
    let org = resolve_org(&store, org_text)?;
    Ok((store, org, configuration))
}

fn resolve_org(store: &Store, text: &str) -> Result<OrgId, String> {
    if let Ok(id) = text.parse::<OrgId>() {
        return store
            .orgs()
            .get(id)
            .map(|org| org.id)
            .map_err(|error| format!("org `{text}`: {error}"));
    }
    store
        .orgs()
        .by_slug(text)
        .map(|org| org.id)
        .map_err(|error| format!("org `{text}`: {error}"))
}

fn resolve_agent(store: &Store, org: OrgId, text: &str) -> Result<Agent, String> {
    if let Ok(id) = text.parse::<AgentId>() {
        return store
            .agents()
            .get(org, id)
            .map_err(|error| format!("agent `{text}`: {error}"));
    }
    store
        .agents()
        .by_slug(org, text)
        .map_err(|error| format!("agent `{text}`: {error}"))
}

pub(crate) fn derive_slug(name: &str) -> String {
    let mut slug = String::with_capacity(name.len());
    let mut last_was_hyphen = false;
    for character in name.chars().flat_map(char::to_lowercase).map(strip_accent) {
        if character.is_ascii_alphanumeric() {
            slug.push(character);
            last_was_hyphen = false;
        } else if !last_was_hyphen && !slug.is_empty() {
            slug.push('-');
            last_was_hyphen = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    slug.truncate(64);
    while slug.ends_with('-') {
        slug.pop();
    }
    slug
}

fn strip_accent(character: char) -> char {
    match character {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        other => other,
    }
}

pub(crate) fn is_valid_slug(slug: &str) -> bool {
    let size = slug.chars().count();
    (3..=64).contains(&size)
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn inherited_label(value: &str) -> &str {
    if value.trim().is_empty() {
        "(instance default)"
    } else {
        value
    }
}

fn summary_line(agent: &Agent) -> String {
    let status = if agent.can_open_turn() {
        "answers"
    } else {
        "does not answer"
    };
    format!(
        "{}  {:<24} slug={:<24} status={:<8} model={}",
        agent.id,
        truncate(&agent.name, 24),
        agent.slug,
        status,
        inherited_label(&agent.model)
    )
}

fn agent_text(agent: &Agent, categories: &[ProductCategoryId]) -> String {
    let department = agent
        .default_department
        .map(|id| id.to_string())
        .unwrap_or_else(|| "-".to_owned());
    let handoff = agent
        .handoff_department
        .map(|id| id.to_string())
        .unwrap_or_else(|| "-".to_owned());
    format!(
        "agent {}\n\
         \x20 name: {}\n\
         \x20 slug: {}\n\
         \x20 description: {}\n\
         \x20 status: {} ({})\n\
         \x20 type: {} · category: {}\n\
         \x20 default department: {}\n\
         \x20 handoff: {} · human department: {}\n\
         \x20 model: {} · provider: {}\n\
         \x20 temperature: {} · max_output_tokens: {}\n\
         \x20 context: {} tokens ({} messages)\n\
         \x20 tool rounds: {} · calls/message: {}\n\
         \x20 rag: top_k {} · cutoff {}\n\
         \x20 product categories: {}\n\
         \x20 version: {}\n",
        agent.id,
        agent.name,
        agent.slug,
        agent.description,
        agent.status.as_text(),
        if agent.can_open_turn() {
            "opens a turn"
        } else {
            "does not open a turn (D-05)"
        },
        agent.agent_type,
        agent.category,
        department,
        if agent.handoff_active {
            "enabled"
        } else {
            "disabled"
        },
        handoff,
        inherited_label(&agent.model),
        inherited_label(&agent.provider),
        agent
            .temperature
            .map(|value| value.to_string())
            .unwrap_or_else(|| "default".to_owned()),
        agent
            .max_output_tokens
            .map(|value| value.to_string())
            .unwrap_or_else(|| "default".to_owned()),
        agent.max_context_tokens,
        agent.max_context_messages,
        agent.max_tool_rounds,
        agent.max_tools_per_message,
        agent.rag_top_k,
        agent.rag_cutoff,
        if categories.is_empty() {
            "none".to_owned()
        } else {
            categories
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        },
        agent.version
    )
}

fn agent_json(agent: &Agent) -> Value {
    json!({
        "id": agent.id.to_string(),
        "org_id": agent.org_id.to_string(),
        "name": agent.name,
        "slug": agent.slug,
        "description": agent.description,
        "status": agent.status.as_text(),
        "opens_turn": agent.can_open_turn(),
        "kind": agent.kind,
        "agent_type": agent.agent_type,
        "category": agent.category,
        "default_department_id": agent.default_department.map(|id| id.to_string()),
        "human_handoff_enabled": agent.handoff_active,
        "human_handoff_department_id": agent.handoff_department.map(|id| id.to_string()),
        "provider": agent.provider,
        "model": agent.model,
        "temperature": agent.temperature,
        "max_output_tokens": agent.max_output_tokens,
        "max_context_messages": agent.max_context_messages,
        "max_context_tokens": agent.max_context_tokens,
        "max_tool_rounds": agent.max_tool_rounds,
        "max_tool_calls_per_message": agent.max_tools_per_message,
        "rag_top_k": agent.rag_top_k,
        "rag_min_score": agent.rag_cutoff,
        "jev": serde_json::from_str::<Value>(&agent.jev_json).unwrap_or_else(|_| json!({})),
        "avatar_version": agent.avatar_version,
        "avatar_border_color": agent.avatar_border_color,
        "version": agent.version,
        "created_at": agent.created_at,
        "updated_at": agent.updated_at,
    })
}

fn instructions_json(instructions: &Instructions) -> Value {
    json!({
        "agent_id": instructions.agent_id.to_string(),
        "org_id": instructions.org_id.to_string(),
        "structured": serde_json::from_str::<Value>(&instructions.structured_json)
            .unwrap_or_else(|_| json!(instructions.structured_json)),
        "markdown": effective_instructions_text(instructions),
        "derived_from_json": instructions.derived_from_json,
        "version": instructions.version,
        "created_at": instructions.created_at,
        "updated_at": instructions.updated_at,
    })
}

fn format_structured_json(text: &str) -> String {
    serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|value| serde_json::to_string_pretty(&value).ok())
        .unwrap_or_else(|| text.to_owned())
}

fn truncate(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let mut short_text: String = text.chars().take(limit.saturating_sub(1)).collect();
    short_text.push('…');
    short_text
}

fn agent_success(agent: &Agent, json: bool, message: &str) -> ExitCode {
    if json {
        print_json(&json!({
            "report_version": 1,
            "mensagem": message,
            "agent": agent_json(agent),
        }));
    } else {
        println!("{message}\n");
        print!("{}", agent_text(agent, &[]));
    }
    ExitCode::SUCCESS
}

fn print_json(value: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
    );
}

fn failure(message: impl AsRef<str>) -> ExitCode {
    eprintln!("{}", message.as_ref());
    ExitCode::from(1)
}
