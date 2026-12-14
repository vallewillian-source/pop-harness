use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Subcommand};
use poph_store::{AvatarDeletion, Page, Store};
use poph_types::{IntegrationId, OrgId};

use crate::config;
use crate::support::{describe, failure, open_with_configuration, parse_id, resolve_org};

#[derive(Debug, Subcommand)]
pub enum AvatarsAction {
    #[command(about = "Removes cached avatar entries and files. Dry run by default")]
    Purge(PurgeArgs),
}

#[derive(Debug, Args)]
pub struct PurgeArgs {
    #[arg(
        long,
        value_name = "ID",
        help = "Integration id to purge. Without it, every integration of the selected orgs"
    )]
    pub integration: Option<String>,
    #[arg(
        long,
        help = "Deletes the entries and files. Without it, only counts what would go"
    )]
    pub apply: bool,
}

pub fn run(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    org: Option<&str>,
    action: AvatarsAction,
) -> ExitCode {
    match action {
        AvatarsAction::Purge(args) => match purge(flag, environment, org, args) {
            Ok(code) => code,
            Err(error) => failure(error),
        },
    }
}

fn purge(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    org: Option<&str>,
    args: PurgeArgs,
) -> Result<ExitCode, String> {
    let (store, harness) = open_with_configuration(flag, environment)?;
    let integration = match args.integration.as_deref() {
        Some(text) => Some(parse_id::<IntegrationId>(text)?),
        None => None,
    };
    let orgs = selected_orgs(&store, org)?;
    let folder = harness.avatars_folder();
    let mut entries = 0_u64;
    let mut files = 0_u64;
    for org_id in orgs {
        let outcome = if args.apply {
            store
                .avatars()
                .delete_for(org_id, integration)
                .map_err(|error| describe(&error))?
        } else {
            store
                .avatars()
                .preview_delete(org_id, integration)
                .map_err(|error| describe(&error))?
        };
        entries += outcome.entries;
        files += collect_files(&folder, org_id, &outcome, args.apply)?;
    }
    if args.apply {
        println!("POP Harness: avatar purge\n");
        println!("entries deleted: {entries}");
        println!("files deleted: {files}");
    } else {
        println!("POP Harness: avatar purge (dry run: nothing will be deleted)\n");
        println!("entries: {entries}");
        println!("files: {files}");
        println!("\nRun with --apply to delete them.");
    }
    Ok(ExitCode::SUCCESS)
}

fn selected_orgs(store: &Store, org: Option<&str>) -> Result<Vec<OrgId>, String> {
    if let Some(text) = org {
        return Ok(vec![resolve_org(store, text)?]);
    }
    let mut ids = Vec::new();
    let mut page = Page::with_limit(200);
    loop {
        let orgs = store.orgs().list(page).map_err(|error| describe(&error))?;
        let count = orgs.len();
        if let Some(last) = orgs.last() {
            page.after = Some(last.id.as_uuid());
        }
        ids.extend(orgs.into_iter().map(|item| item.id));
        if count < 200 {
            break;
        }
    }
    Ok(ids)
}

fn collect_files(
    folder: &std::path::Path,
    org_id: OrgId,
    outcome: &AvatarDeletion,
    apply: bool,
) -> Result<u64, String> {
    let mut deleted = 0_u64;
    for sha256 in &outcome.hashes {
        if !folder.join(org_id.to_string()).join(sha256).is_file() {
            continue;
        }
        if apply {
            let removed = poph_files::avatar::remove(folder, org_id, sha256)
                .map_err(|error| error.to_string())?;
            if removed {
                deleted += 1;
            }
        } else {
            deleted += 1;
        }
    }
    Ok(deleted)
}
