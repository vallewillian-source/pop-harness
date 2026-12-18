use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Subcommand};
use poph_server::case_service::{case_json, detail};
use poph_store::{RecordFilter, Store};
use poph_types::{OrgId, RecordId, RecordStatus};
use serde_json::{Value, json};

use crate::config;
use crate::support::{
    describe, failure, open_with_configuration, parse_id, parse_page, print_json, resolve_agent,
    resolve_org,
};

const REPORT_VERSION: u64 = 1;

#[derive(Debug, Subcommand)]
pub enum CaseAction {
    #[command(about = "Lists the org cases, with filters (first page, in id order)")]
    List(ListArgs),
    #[command(about = "Shows a case: the flow executions, the steps and the answered fields")]
    Show(ShowArgs),
}

#[derive(Debug, Args)]
pub struct ListArgs {
    #[arg(long, help = "Status: `open` or `closed`")]
    pub status: Option<String>,

    #[arg(long, help = "Case agent: id (UUID v7) or slug")]
    pub agent: Option<String>,

    #[arg(long, help = "Conversation channel, for example `whatsapp`")]
    pub channel: Option<String>,

    #[arg(
        long,
        help = "Only cases opened from this instant on, in milliseconds since 1970"
    )]
    pub since: Option<i64>,

    #[arg(
        long,
        default_value_t = 50,
        help = "How many cases to fetch (1 to 200)"
    )]
    pub limit: u32,

    #[arg(long, help = "`next_cursor` of the previous page")]
    pub cursor: Option<String>,

    #[arg(long, help = "JSON output (stable format, with `report_version`)")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ShowArgs {
    #[arg(help = "Case id (UUID v7)")]
    pub case: String,

    #[arg(long, help = "JSON output (stable format, with `report_version`)")]
    pub json: bool,
}

pub fn run(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    org: Option<&str>,
    action: CaseAction,
) -> ExitCode {
    let result = open_with_configuration(flag, environment).and_then(|(store, _configuration)| {
        let org = org
            .ok_or_else(|| "pass --org with the org id (UUID v7) or slug".to_owned())
            .and_then(|text| resolve_org(&store, text))?;
        match action {
            CaseAction::List(args) => list(&store, org, args),
            CaseAction::Show(args) => show(&store, org, args),
        }
    });
    match result {
        Ok(code) => code,
        Err(message) => failure(message),
    }
}

fn list(store: &Store, org: OrgId, args: ListArgs) -> Result<ExitCode, String> {
    let page = parse_page(args.limit, args.cursor.as_deref())?;
    let filter = RecordFilter {
        status: args
            .status
            .as_deref()
            .map(RecordStatus::from_text)
            .transpose()
            .map_err(|error| error.to_string())?,
        agent: match args.agent.as_deref() {
            Some(text) => Some(resolve_agent(store, org, text)?.id),
            None => None,
        },
        channel: match args.channel.as_deref() {
            Some(text) if text.trim().is_empty() => {
                return Err("pass the channel, for example whatsapp".to_owned());
            }
            Some(text) => Some(text.trim().to_owned()),
            None => None,
        },
        since: args.since,
    };
    let cases = store
        .cases()
        .list(org, &filter, page)
        .map_err(|error| describe(&error))?;
    let next_cursor = if cases.len() < page.limit as usize {
        None
    } else {
        cases.last().map(|case| case.id.to_string())
    };
    let no_assistant_anchor = store
        .agents()
        .no_assistant_anchor(org)
        .map_err(|error| describe(&error))?;
    let items: Vec<Value> = cases
        .iter()
        .map(|case| case_json(case, no_assistant_anchor))
        .collect();
    if args.json {
        print_json(&json!({
            "report_version": REPORT_VERSION,
            "org_id": org.to_string(),
            "items": items,
            "next_cursor": next_cursor,
        }));
    } else if items.is_empty() {
        println!("No case matches these filters.");
    } else {
        for item in &items {
            println!(
                "{}  {:<7} agent {}  channel {}  opened at {} (ms since 1970)",
                text_of(&item["id"]),
                text_of(&item["status"]),
                text_of(&item["agent_id"]),
                text_of(&item["channel"]),
                text_of(&item["opened_at"]),
            );
        }
        if let Some(cursor) = &next_cursor {
            println!("\nNext page: --cursor {cursor}");
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn show(store: &Store, org: OrgId, args: ShowArgs) -> Result<ExitCode, String> {
    let case_id: RecordId = parse_id(&args.case)?;
    let body = detail(store, org, case_id).map_err(|error| {
        if error.is_not_found() {
            format!("no case `{}` in this org", args.case)
        } else {
            describe(&error)
        }
    })?;
    if args.json {
        let mut output = body;
        output["report_version"] = json!(REPORT_VERSION);
        print_json(&output);
        return Ok(ExitCode::SUCCESS);
    }
    println!("Case {}", text_of(&body["id"]));
    println!(
        "  status: {}, agent {}, channel {}",
        text_of(&body["status"]),
        text_of(&body["agent_id"]),
        text_of(&body["channel"]),
    );
    let executions = body["executions"].as_array().cloned().unwrap_or_default();
    if executions.is_empty() {
        println!("  no flow executions.");
    }
    for execution in &executions {
        println!(
            "\n  execution {} (flow {}): {}, at node {}",
            text_of(&execution["id"]),
            text_of(&execution["flow_id"]),
            text_of(&execution["status"]),
            text_of(&execution["current_node"]),
        );
        for step in execution["steps"].as_array().cloned().unwrap_or_default() {
            let fields = step["data"]
                .as_object()
                .map(|map| {
                    map.iter()
                        .map(|(name, value)| format!("{name}={}", text_of(value)))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            println!(
                "    step {} ({}): fields [{fields}]",
                text_of(&step["node_id"]),
                text_of(&step["status"]),
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn text_of(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => "-".to_owned(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_of_strips_quotes_and_marks_empty() {
        assert_eq!(text_of(&json!("open")), "open");
        assert_eq!(text_of(&Value::Null), "-");
    }
}
