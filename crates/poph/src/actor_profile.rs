use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Subcommand};
use poph_store::Store;
use poph_types::OrgId;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::config;
use crate::support::{describe, failure, open_store, print_json, resolve_org};

const REPORT_VERSION: u64 = 1;

#[derive(Debug, Subcommand)]
pub enum ActorProfileAction {
    #[command(
        about = "Imports the member names of one org from a members JSON exported by the identity service (one-time backfill)"
    )]
    Import(ImportMembers),
}

#[derive(Debug, Args)]
pub struct ImportMembers {
    #[arg(
        long,
        value_name = "FILE",
        help = "JSON file with the members response (`{\"members\":[{\"user_id\",\"display_name\"}]}`)"
    )]
    pub file: PathBuf,

    #[arg(long, help = "Only reports what would change. Writes nothing")]
    pub dry_run: bool,

    #[arg(long, help = "JSON output (stable format)")]
    pub json: bool,
}

#[derive(Debug, Deserialize)]
struct MembersFile {
    members: Vec<Member>,
}

#[derive(Debug, Deserialize)]
struct Member {
    #[serde(default)]
    user_id: Option<String>,
    #[serde(default)]
    display_name: Option<String>,
}

#[derive(Debug)]
struct PlannedChange {
    actor_id: String,
    display_name: String,
    previous_display_name: Option<String>,
}

#[derive(Debug, Default)]
struct Plan {
    changes: Vec<PlannedChange>,
    unchanged: usize,
    skipped: usize,
}

impl Plan {
    fn created(&self) -> usize {
        self.changes
            .iter()
            .filter(|change| change.previous_display_name.is_none())
            .count()
    }

    fn updated(&self) -> usize {
        self.changes.len() - self.created()
    }
}

pub fn run(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    org: Option<&str>,
    action: ActorProfileAction,
) -> ExitCode {
    match action {
        ActorProfileAction::Import(args) => import(flag, environment, org, args),
    }
}

fn import(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    org: Option<&str>,
    args: ImportMembers,
) -> ExitCode {
    let text = org.unwrap_or_default();
    if text.is_empty() {
        return failure("pass --org with the org id (UUID v7) or slug");
    }
    let store = match open_store(flag, environment) {
        Ok(store) => store,
        Err(error) => return failure(error),
    };
    let org_id = match resolve_org(&store, text) {
        Ok(org_id) => org_id,
        Err(error) => return failure(error),
    };
    let members = match read_members(&args.file) {
        Ok(members) => members,
        Err(error) => return failure(error),
    };
    let known = match known_names(&store, org_id, &members) {
        Ok(known) => known,
        Err(error) => return failure(error),
    };
    let mut plan = plan(members, &known);
    if !args.dry_run {
        match apply(&store, org_id, &mut plan) {
            Ok(()) => {}
            Err(error) => return failure(error),
        }
    }
    let report = report(org_id, &args, &plan);
    if args.json {
        print_json(&report);
    } else {
        print!("{}", text_report(&args, &plan));
    }
    ExitCode::SUCCESS
}

fn read_members(path: &Path) -> Result<Vec<Member>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("could not read `{}`: {error}", path.display()))?;
    let file: MembersFile = serde_json::from_str(&text)
        .map_err(|error| format!("invalid members file `{}`: {error}", path.display()))?;
    Ok(file.members)
}

fn known_names(
    store: &Store,
    org: OrgId,
    members: &[Member],
) -> Result<HashMap<String, String>, String> {
    let mut seen = HashSet::new();
    let mut actor_ids = Vec::new();
    for member in members {
        if let Some(actor_id) = actor_id(member)
            && seen.insert(actor_id.clone())
        {
            actor_ids.push(actor_id);
        }
    }
    store
        .actor_profiles()
        .names_for(org, &actor_ids)
        .map_err(|error| describe(&error))
}

fn actor_id(member: &Member) -> Option<String> {
    let user_id = member.user_id.as_deref()?.trim();
    if user_id.is_empty() {
        return None;
    }
    Some(format!("user:{user_id}"))
}

fn plan(members: Vec<Member>, known: &HashMap<String, String>) -> Plan {
    let mut planned = Plan::default();
    let mut seen = HashSet::new();
    for member in members {
        let Some(actor_id) = actor_id(&member) else {
            planned.skipped += 1;
            continue;
        };
        let display_name = member
            .display_name
            .as_deref()
            .map(str::trim)
            .unwrap_or_default();
        if display_name.is_empty() {
            planned.skipped += 1;
            continue;
        }
        if !seen.insert(actor_id.clone()) {
            planned.skipped += 1;
            continue;
        }
        match known.get(&actor_id) {
            Some(previous) if previous == display_name => planned.unchanged += 1,
            previous => planned.changes.push(PlannedChange {
                actor_id,
                display_name: display_name.to_owned(),
                previous_display_name: previous.cloned(),
            }),
        }
    }
    planned
}

fn apply(store: &Store, org: OrgId, plan: &mut Plan) -> Result<(), String> {
    let profiles = store.actor_profiles();
    let changes = std::mem::take(&mut plan.changes);
    let mut applied = Vec::new();
    for change in changes {
        match profiles.remember(org, &change.actor_id, &change.display_name) {
            Ok(true) => applied.push(change),
            Ok(false) => plan.unchanged += 1,
            Err(error) => return Err(describe(&error)),
        }
    }
    plan.changes = applied;
    Ok(())
}

fn report(org: OrgId, args: &ImportMembers, plan: &Plan) -> Value {
    let changes: Vec<Value> = plan
        .changes
        .iter()
        .map(|change| {
            json!({
                "actor_id": change.actor_id,
                "display_name": change.display_name,
                "previous_display_name": change.previous_display_name,
            })
        })
        .collect();
    json!({
        "report_version": REPORT_VERSION,
        "org_id": org.to_string(),
        "file": args.file.display().to_string(),
        "dry_run": args.dry_run,
        "created": plan.created(),
        "updated": plan.updated(),
        "unchanged": plan.unchanged,
        "skipped": plan.skipped,
        "changes": changes,
    })
}

fn text_report(args: &ImportMembers, plan: &Plan) -> String {
    let mut text = String::new();
    text.push_str(&format!(
        "actor profiles from `{}`{}\n",
        args.file.display(),
        if args.dry_run {
            " (dry run: nothing written)"
        } else {
            ""
        }
    ));
    text.push_str(&format!("  created: {}\n", plan.created()));
    text.push_str(&format!("  updated: {}\n", plan.updated()));
    text.push_str(&format!("  unchanged: {}\n", plan.unchanged));
    text.push_str(&format!("  skipped: {}\n", plan.skipped));
    if !plan.changes.is_empty() {
        text.push('\n');
        let verb = if args.dry_run { "would " } else { "" };
        for change in &plan.changes {
            match &change.previous_display_name {
                Some(previous) => text.push_str(&format!(
                    "  {verb}update {}: {previous} -> {}\n",
                    change.actor_id, change.display_name
                )),
                None => text.push_str(&format!(
                    "  {verb}create {}: {}\n",
                    change.actor_id, change.display_name
                )),
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(user_id: Option<&str>, display_name: Option<&str>) -> Member {
        Member {
            user_id: user_id.map(str::to_owned),
            display_name: display_name.map(str::to_owned),
        }
    }

    #[test]
    fn plan_creates_updates_unchanged_and_skips_blank_names() {
        let known = HashMap::from([
            ("user:usr_two".to_owned(), "Bia Lima".to_owned()),
            ("user:usr_three".to_owned(), "Caio Reis".to_owned()),
        ]);
        let plan = plan(
            vec![
                member(Some("usr_one"), Some("Ana Souza")),
                member(Some("usr_two"), Some("Bia Souza")),
                member(Some("usr_three"), Some("Caio Reis")),
                member(Some("usr_four"), Some("   ")),
                member(None, Some("No User")),
                member(Some("usr_five"), None),
            ],
            &known,
        );
        assert_eq!(plan.created(), 1);
        assert_eq!(plan.updated(), 1);
        assert_eq!(plan.unchanged, 1);
        assert_eq!(plan.skipped, 3);
        assert_eq!(plan.changes[0].actor_id, "user:usr_one");
        assert_eq!(plan.changes[0].display_name, "Ana Souza");
        assert_eq!(plan.changes[0].previous_display_name, None);
        assert_eq!(plan.changes[1].actor_id, "user:usr_two");
        assert_eq!(
            plan.changes[1].previous_display_name.as_deref(),
            Some("Bia Lima")
        );
    }

    #[test]
    fn duplicate_member_is_counted_once() {
        let known = HashMap::new();
        let plan = plan(
            vec![
                member(Some("usr_one"), Some("Ana Souza")),
                member(Some("usr_one"), Some("Ana Ribeiro")),
            ],
            &known,
        );
        assert_eq!(plan.created(), 1);
        assert_eq!(plan.skipped, 1);
        assert_eq!(plan.changes[0].display_name, "Ana Souza");
    }

    #[test]
    fn names_are_trimmed_and_user_ids_are_prefixed() {
        let plan = plan(
            vec![member(Some("  usr_one  "), Some("  Ana Souza  "))],
            &HashMap::new(),
        );
        assert_eq!(plan.changes[0].actor_id, "user:usr_one");
        assert_eq!(plan.changes[0].display_name, "Ana Souza");
    }

    #[test]
    fn members_file_requires_the_members_array() {
        assert!(serde_json::from_str::<MembersFile>(r#"{"members":[]}"#).is_ok());
        let error = serde_json::from_str::<MembersFile>(r#"{"names":[]}"#).unwrap_err();
        assert!(error.to_string().contains("members"), "{error}");
    }

    #[test]
    fn text_report_names_the_counts_and_the_changes() {
        let args = ImportMembers {
            file: PathBuf::from("members.json"),
            dry_run: true,
            json: false,
        };
        let plan = Plan {
            changes: vec![PlannedChange {
                actor_id: "user:usr_one".to_owned(),
                display_name: "Ana Souza".to_owned(),
                previous_display_name: None,
            }],
            unchanged: 2,
            skipped: 1,
        };
        let text = text_report(&args, &plan);
        assert!(text.contains("dry run: nothing written"), "{text}");
        assert!(text.contains("created: 1"), "{text}");
        assert!(text.contains("updated: 0"), "{text}");
        assert!(text.contains("unchanged: 2"), "{text}");
        assert!(text.contains("skipped: 1"), "{text}");
        assert!(
            text.contains("would create user:usr_one: Ana Souza"),
            "{text}"
        );
    }
}
