use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Subcommand};
use poph_store::{BackfillReport, ContactPurgeSelector, Page, PurgeReport, Store};
use poph_types::{IntegrationId, OrgId};

use crate::config;
use crate::support::{describe, failure, open_with_configuration, parse_id, resolve_org};

#[derive(Debug, Subcommand)]
pub enum ContactsAction {
    #[command(about = "Loads contacts from existing conversations (dry run by default)")]
    Backfill(BackfillArgs),
    #[command(about = "Deletes contacts by org, integration or org contact (dry run by default)")]
    Purge(PurgeArgs),
}

#[derive(Debug, Args)]
pub struct BackfillArgs {
    #[arg(
        long,
        value_name = "ID",
        help = "Integration id to load from. Without it, every eligible integration of the selected orgs"
    )]
    pub integration: Option<String>,
    #[arg(
        long,
        help = "Creates the contacts. Without it, only counts what would be created"
    )]
    pub apply: bool,
}

#[derive(Debug, Args)]
pub struct PurgeArgs {
    #[arg(
        long,
        value_name = "ID",
        help = "Integration id to purge. Without it and without --contact, every integration of the org",
        conflicts_with = "contact"
    )]
    pub integration: Option<String>,
    #[arg(
        long,
        value_name = "ID",
        help = "Org contact id to purge, with its origins",
        conflicts_with = "integration"
    )]
    pub contact: Option<String>,
    #[arg(
        long,
        help = "Deletes the contacts. Without it, only counts what would go"
    )]
    pub apply: bool,
}

pub fn run(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    org: Option<&str>,
    action: ContactsAction,
) -> ExitCode {
    match action {
        ContactsAction::Backfill(args) => match backfill(flag, environment, org, args) {
            Ok(code) => code,
            Err(error) => failure(error),
        },
        ContactsAction::Purge(args) => match purge(flag, environment, org, args) {
            Ok(code) => code,
            Err(error) => failure(error),
        },
    }
}

fn backfill(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    org: Option<&str>,
    args: BackfillArgs,
) -> Result<ExitCode, String> {
    let (store, _) = open_with_configuration(flag, environment)?;
    let integration = match args.integration.as_deref() {
        Some(text) => Some(parse_id::<IntegrationId>(text)?),
        None => None,
    };
    let orgs = selected_orgs(&store, org)?;
    let mut total = BackfillReport::default();
    for org_id in orgs {
        let outcome = if args.apply {
            store
                .contact_admin()
                .backfill_apply(org_id, integration)
                .map_err(|error| describe(&error))?
        } else {
            store
                .contact_admin()
                .backfill_preview(org_id, integration)
                .map_err(|error| describe(&error))?
        };
        total.peers += outcome.peers;
        total.channel_created += outcome.channel_created;
        total.channel_existing += outcome.channel_existing;
        total.org_changed += outcome.org_changed;
        total.paused_integrations += outcome.paused_integrations;
    }
    if args.apply {
        println!("POP Harness: contacts backfill\n");
        println!("peers: {}", total.peers);
        println!("channel contacts created: {}", total.channel_created);
        println!(
            "channel contacts already present: {}",
            total.channel_existing
        );
        println!("org contacts changed: {}", total.org_changed);
        println!("paused integrations skipped: {}", total.paused_integrations);
    } else {
        println!("POP Harness: contacts backfill (dry run: nothing will be created)\n");
        println!("peers: {}", total.peers);
        println!("channel contacts created: {}", total.channel_created);
        println!(
            "channel contacts already present: {}",
            total.channel_existing
        );
        println!("org contacts changed: {}", total.org_changed);
        println!("paused integrations skipped: {}", total.paused_integrations);
        println!("\nRun with --apply to create them.");
    }
    Ok(ExitCode::SUCCESS)
}

fn purge(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    org: Option<&str>,
    args: PurgeArgs,
) -> Result<ExitCode, String> {
    let text = org.ok_or_else(|| "pass --org with the org id (UUID v7) or slug".to_owned())?;
    let (store, _) = open_with_configuration(flag, environment)?;
    let org_id: OrgId = resolve_org(&store, text)?;
    let selector = if let Some(contact) = args.contact.as_deref() {
        ContactPurgeSelector::Contact(contact.trim().to_owned())
    } else if let Some(integration) = args.integration.as_deref() {
        ContactPurgeSelector::Integration(parse_id::<IntegrationId>(integration)?)
    } else {
        ContactPurgeSelector::Org
    };
    let outcome: PurgeReport = if args.apply {
        store
            .contact_admin()
            .purge_apply(org_id, &selector)
            .map_err(|error| describe(&error))?
    } else {
        store
            .contact_admin()
            .purge_preview(org_id, &selector)
            .map_err(|error| describe(&error))?
    };
    print_purge(&outcome, args.apply);
    Ok(ExitCode::SUCCESS)
}

fn print_purge(outcome: &PurgeReport, apply: bool) {
    if apply {
        println!("POP Harness: contacts purge\n");
        println!("channel contacts deleted: {}", outcome.channel_contacts);
        println!("org contacts deleted: {}", outcome.org_contacts);
        println!("org origins deleted: {}", outcome.org_origins);
        println!(
            "saved names lost: {} (they only return by reconnecting the channel with the QR code)",
            outcome.saved_names
        );
    } else {
        println!("POP Harness: contacts purge (dry run: nothing will be deleted)\n");
        println!("channel contacts: {}", outcome.channel_contacts);
        println!("org contacts: {}", outcome.org_contacts);
        println!("org origins: {}", outcome.org_origins);
        println!(
            "saved names that would be lost: {} (they only return by reconnecting the channel with the QR code)",
            outcome.saved_names
        );
        println!("\nRun with --apply to delete them.");
    }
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
