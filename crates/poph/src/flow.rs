use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Subcommand};
use poph_server::flow_service::{
    Actor, Diagnostic, FlowError, FlowOperations, RevisionCache, audit, comparison_json, flow_json,
    flow_with_draft_json, revision_summary_json, validation_json,
};
use poph_store::{FlowFilter, Store};
use poph_types::{HarnessConfig, OrgId};
use serde_json::{Value, json};

use crate::config;
use crate::support::{
    describe, failure, open_with_configuration, parse_page, parse_status, print_json,
    resolve_agent, resolve_flow, resolve_org,
};

const REPORT_VERSION: u64 = 1;

#[derive(Debug, Subcommand)]
pub enum FlowAction {
    #[command(
        about = "Compiles and validates a script without writing anything. Exits with 1 on error"
    )]
    Validate(FileArgs),
    #[command(
        about = "Publishes the script as a new revision. If the flow does not exist yet, creates it and publishes revision 1"
    )]
    Publish(PublishArgs),
    #[command(about = "Lists the org flows (first page, in id order)")]
    List(ListArgs),
    #[command(
        about = "Shows a flow: the draft and the revision in force today. Accepts id or slug"
    )]
    Show(ReferenceArgs),
    #[command(
        about = "Compares two revisions: what changed and how many conversations are in each one"
    )]
    Diff(DiffArgs),
    #[command(
        about = "Shows the script in canonical form. With `--write`, writes it to the file itself"
    )]
    Format(FormatArgs),
    #[command(about = "Releases the flow to an agent (the agent only uses flows released to it)")]
    Release(PermissionArgs),
    #[command(about = "Withdraws the flow permission from an agent")]
    Withdraw(PermissionArgs),
}

#[derive(Debug, Args)]
pub struct FileArgs {
    #[arg(id = "arquivo", value_name = "FILE", help = "Flow script file")]
    pub file: PathBuf,

    #[arg(long, help = "JSON output (stable format, with `versao_relatorio`)")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct PublishArgs {
    #[arg(id = "arquivo", value_name = "FILE", help = "Script file to publish")]
    pub file: PathBuf,

    #[arg(
        long,
        help = "Flow version read with `show` (`If-Match`). Required when the flow already exists"
    )]
    pub if_match: Option<u64>,

    #[arg(long, help = "JSON output (stable format, with `versao_relatorio`)")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ListArgs {
    #[arg(
        long,
        help = "Status: `active` or `inactive`. Without it, lists every flow"
    )]
    pub status: Option<String>,

    #[arg(
        long,
        default_value_t = 50,
        help = "How many flows to fetch (1 to 200)"
    )]
    pub limit: u32,

    #[arg(long, help = "`next_cursor` of the previous page")]
    pub cursor: Option<String>,

    #[arg(long, help = "JSON output (stable format, with `versao_relatorio`)")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ReferenceArgs {
    #[arg(id = "fluxo", value_name = "FLOW", help = "Flow id (UUID v7) or slug")]
    pub flow: String,

    #[arg(long, help = "JSON output (stable format, with `versao_relatorio`)")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct DiffArgs {
    #[arg(id = "fluxo", value_name = "FLOW", help = "Flow id (UUID v7) or slug")]
    pub flow: String,

    #[arg(
        long = "from",
        value_name = "FROM",
        id = "from",
        help = "Old revision number. Default: the new revision minus 1"
    )]
    pub from: Option<u64>,

    #[arg(
        long = "to",
        value_name = "TO",
        id = "to",
        help = "New revision number. Default: the revision in force today"
    )]
    pub to: Option<u64>,

    #[arg(long, help = "JSON output (stable format, with `versao_relatorio`)")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct FormatArgs {
    #[arg(id = "arquivo", value_name = "FILE", help = "Script file to format")]
    pub file: PathBuf,

    #[arg(
        long = "write",
        id = "write",
        help = "Writes the result to the file itself instead of showing it"
    )]
    pub write: bool,

    #[arg(long, help = "JSON output (stable format, with `versao_relatorio`)")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct PermissionArgs {
    #[arg(
        id = "agente",
        value_name = "AGENT",
        help = "Agent: id (UUID v7) or slug"
    )]
    pub agent: String,

    #[arg(
        long = "flow",
        id = "fluxo",
        value_name = "FLOW",
        help = "Flow: id (UUID v7) or slug"
    )]
    pub flow: String,

    #[arg(long, help = "JSON output (stable format, with `versao_relatorio`)")]
    pub json: bool,
}

struct Session {
    store: Store,
    cache: RevisionCache,
    config: HarnessConfig,
}

impl Session {
    fn open(flag: Option<PathBuf>, environment: &config::Environment) -> Result<Self, String> {
        let (store, config) = open_with_configuration(flag, environment)?;
        let cache = RevisionCache::new(
            usize::try_from(config.flows.revision_cache_mb).unwrap_or(usize::MAX),
        );
        Ok(Self {
            store,
            cache,
            config,
        })
    }

    fn operations(&self) -> FlowOperations<'_> {
        FlowOperations::new(&self.store, &self.cache, &self.config)
    }

    fn org(&self, text: Option<&str>) -> Result<OrgId, String> {
        let text = text.ok_or_else(|| "pass --org with the org id (UUID v7) or slug".to_owned())?;
        resolve_org(&self.store, text)
    }
}

pub fn run(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    org: Option<&str>,
    action: FlowAction,
) -> ExitCode {
    let result = match action {
        FlowAction::Validate(args) => {
            Session::open(flag, environment).and_then(|session| validate(&session, org, args))
        }
        FlowAction::Format(args) => {
            Session::open(flag, environment).and_then(|session| format(&session, args))
        }
        FlowAction::Publish(args) => {
            Session::open(flag, environment).and_then(|session| publish(&session, org, args))
        }
        FlowAction::List(args) => {
            Session::open(flag, environment).and_then(|session| list(&session, org, args))
        }
        FlowAction::Show(args) => {
            Session::open(flag, environment).and_then(|session| show(&session, org, args))
        }
        FlowAction::Diff(args) => {
            Session::open(flag, environment).and_then(|session| diff(&session, org, args))
        }
        FlowAction::Release(args) => Session::open(flag, environment)
            .and_then(|session| permission(&session, org, args, true)),
        FlowAction::Withdraw(args) => Session::open(flag, environment)
            .and_then(|session| permission(&session, org, args, false)),
    };
    match result {
        Ok(exit_code) => exit_code,
        Err(message) => failure(message),
    }
}

fn validate(session: &Session, org: Option<&str>, args: FileArgs) -> Result<ExitCode, String> {
    let source = read_script(&args.file)?;
    let org = match org {
        Some(text) => Some(resolve_org(&session.store, text)?),
        None => None,
    };
    let validation = session
        .operations()
        .validate(org, &source)
        .map_err(|error| describe(&error))?;
    if args.json {
        print_json(&with_version(validation_json(&validation)));
    } else {
        if validation.is_valid() {
            println!("{}: valid script.", args.file.display());
        } else {
            println!("{}: invalid script.", args.file.display());
        }
        print_diagnostics(&validation.diagnostics);
        for resolution in &validation.resolutions {
            match &resolution.department_id {
                Some(id) => println!("  department \"{}\": found ({id})", resolution.name),
                None => println!(
                    "  department \"{}\": not found in this org",
                    resolution.name
                ),
            }
        }
    }
    Ok(exit_code(validation.is_valid()))
}

fn format(session: &Session, args: FormatArgs) -> Result<ExitCode, String> {
    let source = read_script(&args.file)?;
    let text = match session.operations().format(&source) {
        Ok(text) => text,
        Err(FlowError::InvalidScript(diagnostics)) => {
            print_diagnostics(&diagnostics);
            let errors = diagnostics.iter().filter(|d| d.is_error()).count();
            return Err(format!(
                "the script does not compile: {errors} error(s) to fix before formatting"
            ));
        }
        Err(other) => return Err(other.to_string()),
    };
    if args.write {
        fs::write(&args.file, &text)
            .map_err(|error| format!("could not write `{}`: {error}", args.file.display()))?;
    }
    if args.json {
        print_json(&json!({
            "versao_relatorio": REPORT_VERSION,
            "source": text,
            "written": args.write,
        }));
    } else if args.write {
        println!(
            "{}: formatted and written to the file itself.",
            args.file.display()
        );
    } else {
        print!("{text}");
    }
    Ok(ExitCode::SUCCESS)
}

fn publish(session: &Session, org: Option<&str>, args: PublishArgs) -> Result<ExitCode, String> {
    let org = session.org(org)?;
    let source = read_script(&args.file)?;
    let ops = session.operations();
    let compiled = ops.compile(&source);
    if compiled.has_error() {
        print_diagnostics(&compiled.diagnostics);
        let errors = compiled.diagnostics.iter().filter(|d| d.is_error()).count();
        return Err(format!(
            "the script does not pass validation: {errors} error(s) to fix; nothing was written"
        ));
    }
    let Some(ir) = compiled.ir.as_ref() else {
        return Err("internal error: the compiler did not return the script structure".to_owned());
    };
    let actor = Actor::cli();
    let existing = session
        .store
        .flows()
        .by_slug(org, &ir.flow.id)
        .map_err(|error| describe(&error))?;
    match existing {
        None => {
            let creation = ops
                .create(org, &source, true, &actor)
                .map_err(|error| error.to_string())?;
            let publication = creation.publication.as_ref().ok_or_else(|| {
                "internal error: the creation did not publish revision 1".to_owned()
            })?;
            if args.json {
                print_json(&json!({
                    "versao_relatorio": REPORT_VERSION,
                    "created": true,
                    "flow": flow_with_draft_json(&creation.flow),
                    "revision": revision_summary_json(&publication.revision),
                    "warnings": publication.warnings,
                }));
            } else {
                println!(
                    "flow `{}` created and published as revision {}.",
                    creation.flow.slug, publication.revision.numero
                );
                print_diagnostics(&publication.warnings);
            }
        }
        Some(flow) => {
            let expected = args.if_match.ok_or_else(|| {
                format!(
                    "flow `{}` already exists: pass --if-match with the current version (see it with \
                     `poph --org ... flow show {}`)",
                    flow.slug, flow.slug
                )
            })?;
            let publication = ops
                .publish(org, &flow, expected, &source, &actor)
                .map_err(|error| error.to_string())?;
            if args.json {
                print_json(&json!({
                    "versao_relatorio": REPORT_VERSION,
                    "created": false,
                    "flow_id": flow.id.to_string(),
                    "revision": revision_summary_json(&publication.revision),
                    "version": publication.flow_version,
                    "warnings": publication.warnings,
                }));
            } else {
                println!(
                    "flow `{}` published as revision {}.",
                    flow.slug, publication.revision.numero
                );
                print_diagnostics(&publication.warnings);
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn list(session: &Session, org: Option<&str>, args: ListArgs) -> Result<ExitCode, String> {
    let org = session.org(org)?;
    let page = parse_page(args.limit, args.cursor.as_deref())?;
    let filter = FlowFilter {
        status: args.status.as_deref().map(parse_status).transpose()?,
    };
    let flows = session
        .store
        .flows()
        .list(org, &filter, page)
        .map_err(|error| describe(&error))?;
    let next_cursor = if flows.len() < page.limit as usize {
        None
    } else {
        flows.last().map(|flow| flow.id.to_string())
    };
    let items: Vec<Value> = flows.iter().map(flow_json).collect();
    if args.json {
        print_json(&json!({
            "versao_relatorio": REPORT_VERSION,
            "org_id": org.to_string(),
            "items": items,
            "next_cursor": next_cursor,
        }));
    } else if items.is_empty() {
        println!("No flow in this org.");
    } else {
        for item in &items {
            println!(
                "{}  {:<9} {:<28} {}  (revision {}, version {})",
                json_value_text(&item["id"]),
                json_value_text(&item["status"]),
                json_value_text(&item["slug"]),
                json_value_text(&item["name"]),
                json_value_text(&item["current_revision"]),
                json_value_text(&item["version"]),
            );
        }
        if let Some(cursor) = &next_cursor {
            println!("\nNext page: --cursor {cursor}");
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn show(session: &Session, org: Option<&str>, args: ReferenceArgs) -> Result<ExitCode, String> {
    let org = session.org(org)?;
    let flow = resolve_flow(&session.store, org, &args.flow)?;
    let revision = session
        .store
        .revisions()
        .current(org, flow.id)
        .map_err(|error| describe(&error))?;
    let mut body = flow_with_draft_json(&flow);
    body["revision"] = revision.as_ref().map_or(Value::Null, revision_summary_json);
    if args.json {
        print_json(&with_version(body));
        return Ok(ExitCode::SUCCESS);
    }
    println!("flow `{}` — {}", flow.slug, flow.name);
    println!("  id: {}", flow.id);
    println!("  status: {}", json_value_text(&body["status"]));
    println!("  version: {}", flow.version);
    match &revision {
        Some(r) => println!(
            "  revision in force today: {} (published by {})",
            r.numero, r.publicada_por
        ),
        None => println!("  revision in force today: none (draft only)"),
    }
    println!("\nDraft:\n{}", flow.rascunho_fonte);
    Ok(ExitCode::SUCCESS)
}

fn diff(session: &Session, org: Option<&str>, args: DiffArgs) -> Result<ExitCode, String> {
    let org = session.org(org)?;
    let flow = resolve_flow(&session.store, org, &args.flow)?;
    let comparison = session
        .operations()
        .compare(org, &flow, args.from, args.to)
        .map_err(|error| error.to_string())?;
    if args.json {
        print_json(&with_version(comparison_json(flow.id, &comparison)));
        return Ok(ExitCode::SUCCESS);
    }
    println!(
        "revision {} → revision {}: {} change(s).",
        comparison.from.numero,
        comparison.to.numero,
        comparison.changes.len()
    );
    println!(
        "  active conversations: {} in revision {}, {} in revision {}.",
        comparison.active_from, comparison.from.numero, comparison.active_to, comparison.to.numero
    );
    for change in &comparison.changes {
        println!("  - {}", change.text);
    }
    Ok(ExitCode::SUCCESS)
}

fn permission(
    session: &Session,
    org: Option<&str>,
    args: PermissionArgs,
    release: bool,
) -> Result<ExitCode, String> {
    let org = session.org(org)?;
    let flow = resolve_flow(&session.store, org, &args.flow)?;
    let agent = resolve_agent(&session.store, org, &args.agent)?;
    let result = if release {
        session.store.flows().release(org, agent.id, flow.id)
    } else {
        session.store.flows().revoke(org, agent.id, flow.id)
    };
    result.map_err(|error| describe(&error))?;
    audit(
        &session.store,
        org,
        &Actor::cli(),
        "agent_flows_update",
        "agent",
        agent.id.to_string(),
    )
    .map_err(|error| describe(&error))?;
    let action = if release { "released" } else { "withdrawn" };
    if args.json {
        print_json(&json!({
            "versao_relatorio": REPORT_VERSION,
            "org_id": org.to_string(),
            "agent_id": agent.id.to_string(),
            "flow_id": flow.id.to_string(),
            "action": action,
        }));
    } else if release {
        println!("flow `{}` released to agent `{}`.", flow.slug, agent.name);
    } else {
        println!(
            "flow `{}` withdrawn from agent `{}`.",
            flow.slug, agent.name
        );
    }
    Ok(ExitCode::SUCCESS)
}

fn read_script(file: &Path) -> Result<String, String> {
    fs::read_to_string(file)
        .map_err(|error| format!("could not read `{}`: {error}", file.display()))
}

fn exit_code(without_error: bool) -> ExitCode {
    if without_error {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn with_version(mut value: Value) -> Value {
    value["versao_relatorio"] = json!(REPORT_VERSION);
    value
}

fn json_value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => "-".to_owned(),
        other => other.to_string(),
    }
}

fn print_diagnostics(diagnostics: &[Diagnostic]) {
    for diagnostic in diagnostics {
        let location = match (diagnostic.line(), diagnostic.column()) {
            (Some(line), Some(column)) => format!("line {line}, column {column}: "),
            _ => String::new(),
        };
        println!(
            "  {location}{} {}: {}",
            diagnostic.severity.as_text(),
            diagnostic.code.as_text(),
            diagnostic.message
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_code_reflects_error() {
        assert_eq!(exit_code(true), ExitCode::SUCCESS);
        assert_eq!(exit_code(false), ExitCode::from(1));
    }

    #[test]
    fn json_value_text_unquotes_strings_and_marks_null() {
        assert_eq!(json_value_text(&json!("active")), "active");
        assert_eq!(json_value_text(&Value::Null), "-");
        assert_eq!(json_value_text(&json!(3)), "3");
    }

    #[test]
    fn with_version_adds_report_version() {
        let value = with_version(json!({ "valid": true }));
        assert_eq!(value["versao_relatorio"], 1);
        assert_eq!(value["valid"], true);
    }
}
