use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Subcommand};
use poph_store::{NewOrg, Org, OrgChange, Store};
use serde_json::{Value, json};

use crate::agent::{derive_slug, is_valid_slug};
use crate::config;
use crate::support::{
    count_all, describe, failure, json_from_text, open_store, parse_status, print_json,
    require_offline, resolve_org, status_label, validate_config_json, validate_limit,
    validate_text,
};

#[derive(Debug, Subcommand)]
pub enum OrgAction {
    #[command(about = "Creates an org")]
    Create(CreateOrg),
    #[command(about = "Lists the orgs (first page, by id)")]
    List(ListOrgs),
    #[command(about = "Shows an org and how many agents it has")]
    Show(OrgRef),
    #[command(about = "Updates an org with `--if-match` (the version read before)")]
    Update(UpdateOrg),
    #[command(
        about = "Deletes the org. If it has content, requires `--force` and deletes everything with it"
    )]
    Delete(DeleteOrg),
}

#[derive(Debug, Args)]
pub struct CreateOrg {
    #[arg(long, help = "Display name (up to 120 characters)")]
    pub name: String,

    #[arg(
        long,
        help = "Unique slug (`^[a-z0-9-]{3,64}$`). Without it, it is derived from the name"
    )]
    pub slug: Option<String>,

    #[arg(long, help = "JSON output (stable format)")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ListOrgs {
    #[arg(long, default_value_t = 50, help = "How many orgs to fetch (1 to 200)")]
    pub limit: u32,

    #[arg(long, help = "JSON output (stable format)")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct OrgRef {
    #[arg(help = "Org id (UUID v7) or slug")]
    pub org: String,

    #[arg(long, help = "JSON output (stable format)")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct UpdateOrg {
    #[arg(help = "Org id (UUID v7) or slug")]
    pub org: String,

    #[arg(long, help = "Version read with `show` (`If-Match`). Required")]
    pub if_match: u64,

    #[arg(long, help = "New name")]
    pub name: Option<String>,

    #[arg(long, help = "New status: `active`, `inactive` or `archived`")]
    pub status: Option<String>,

    #[arg(
        long,
        help = "New org configuration (JSON object: retention, limits, model defaults)"
    )]
    pub config_json: Option<String>,

    #[arg(long, help = "JSON output (stable format)")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct DeleteOrg {
    #[arg(help = "Org id (UUID v7) or slug")]
    pub org: String,

    #[arg(
        long,
        help = "Confirms the deletion when the org has content (agents, categories, departments, tokens)"
    )]
    pub force: bool,

    #[arg(long, help = "JSON output (stable format)")]
    pub json: bool,
}

pub fn run(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    offline: bool,
    action: OrgAction,
) -> ExitCode {
    if let Err(error) = require_offline(offline) {
        return failure(error);
    }
    let store = match open_store(flag, environment) {
        Ok(store) => store,
        Err(error) => return failure(error),
    };
    match action {
        OrgAction::Create(args) => create(&store, args),
        OrgAction::List(args) => list(&store, args),
        OrgAction::Show(args) => show(&store, args),
        OrgAction::Update(args) => update(&store, args),
        OrgAction::Delete(args) => delete(&store, args),
    }
}

fn create(store: &Store, args: CreateOrg) -> ExitCode {
    let name = match validate_text("name", &args.name, 120) {
        Ok(name) => name,
        Err(error) => return failure(error),
    };
    let slug = args.slug.clone().unwrap_or_else(|| derive_slug(&name));
    if !is_valid_slug(&slug) {
        return failure(format!(
            "invalid slug `{slug}`: use 3 to 64 characters, only a-z, 0-9 and `-`"
        ));
    }
    match store.orgs().by_slug(&slug) {
        Ok(_) => return failure(format!("an org with slug `{slug}` already exists")),
        Err(error) if error.is_not_found() => {}
        Err(error) => return failure(describe(&error)),
    }
    let new_org = NewOrg {
        name,
        slug,
        config_json: String::new(),
    };
    match store.orgs().create(new_org) {
        Ok(org) => print_org(&org, args.json, "org created", None),
        Err(error) => failure(describe(&error)),
    }
}

fn list(store: &Store, args: ListOrgs) -> ExitCode {
    let page = match validate_limit(args.limit) {
        Ok(page) => page,
        Err(error) => return failure(error),
    };
    match store.orgs().list(page) {
        Ok(orgs) => {
            if args.json {
                let items: Vec<Value> = orgs.iter().map(json_org).collect();
                print_json(&json!({
                    "report_version": 1,
                    "total": items.len(),
                    "orgs": items,
                }));
            } else if orgs.is_empty() {
                println!("No org registered.");
            } else {
                for org in &orgs {
                    println!(
                        "{}  slug={:<24} status={:<9} {}",
                        org.id,
                        org.slug,
                        status_label(org.status),
                        org.name
                    );
                }
                println!("\n{} org(s).", orgs.len());
            }
            ExitCode::SUCCESS
        }
        Err(error) => failure(describe(&error)),
    }
}

fn show(store: &Store, args: OrgRef) -> ExitCode {
    let id = match resolve_org(store, &args.org) {
        Ok(id) => id,
        Err(error) => return failure(error),
    };
    let org = match store.orgs().get(id) {
        Ok(org) => org,
        Err(error) => return failure(describe(&error)),
    };
    let agents = match count_agents(store, id) {
        Ok(total) => total,
        Err(error) => return failure(error),
    };
    print_org(&org, args.json, "", Some(agents))
}

fn update(store: &Store, args: UpdateOrg) -> ExitCode {
    let id = match resolve_org(store, &args.org) {
        Ok(id) => id,
        Err(error) => return failure(error),
    };
    let name = match args
        .name
        .as_deref()
        .map(|name| validate_text("name", name, 120))
        .transpose()
    {
        Ok(name) => name,
        Err(error) => return failure(error),
    };
    let status = match args.status.as_deref().map(parse_status).transpose() {
        Ok(status) => status,
        Err(error) => return failure(error),
    };
    let config_json = match args
        .config_json
        .as_deref()
        .map(validate_config_json)
        .transpose()
    {
        Ok(config) => config,
        Err(error) => return failure(error),
    };
    if name.is_none() && status.is_none() && config_json.is_none() {
        return failure("nothing to change: pass --name, --status or --config-json");
    }
    let change = OrgChange {
        name,
        status,
        config_json,
    };
    match store.orgs().update(id, args.if_match, change) {
        Ok(org) => print_org(&org, args.json, "org updated", None),
        Err(error) => failure(describe(&error)),
    }
}

fn delete(store: &Store, args: DeleteOrg) -> ExitCode {
    let id = match resolve_org(store, &args.org) {
        Ok(id) => id,
        Err(error) => return failure(error),
    };
    let content = match org_content(store, id) {
        Ok(content) => content,
        Err(error) => return failure(error),
    };
    if content.total() > 0 && !args.force {
        return failure(format!(
            "the org has content ({}). Deleting the org deletes all of it too, and the products of the \
             categories. To confirm, repeat the command with --force",
            content.summary()
        ));
    }
    let result = if args.force {
        store
            .orgs()
            .delete_forced(id)
            .map_err(|error| describe(&error))
    } else {
        store.orgs().delete(id).map(|()| 0u64).map_err(|error| {
            if matches!(
                error,
                poph_store::StoreError::Domain(poph_types::DomainError::Conflict { .. })
            ) {
                "the org has agents: delete the agents first, or repeat with --force".to_owned()
            } else {
                describe(&error)
            }
        })
    };
    match result {
        Ok(agents_removed) => {
            if args.json {
                print_json(&json!({
                    "report_version": 1,
                    "removida": true,
                    "org_id": id.to_string(),
                    "agentes_removidos": agents_removed,
                    "categorias_removidas": content.categories,
                    "departamentos_removidos": content.departments,
                    "tokens_removidos": content.tokens,
                }));
            } else {
                println!("org {id} deleted ({})", content.summary());
            }
            ExitCode::SUCCESS
        }
        Err(error) => failure(error),
    }
}

fn plural(count: usize, singular: &str, plural: &str) -> String {
    if count == 1 {
        format!("{count} {singular}")
    } else {
        format!("{count} {plural}")
    }
}

struct Content {
    agents: usize,
    categories: usize,
    departments: usize,
    tokens: usize,
}

impl Content {
    fn total(&self) -> usize {
        self.agents + self.categories + self.departments + self.tokens
    }

    fn summary(&self) -> String {
        format!(
            "{}, {}, {}, {}",
            plural(self.agents, "agent", "agents"),
            plural(self.categories, "category", "categories"),
            plural(self.departments, "department", "departments"),
            plural(self.tokens, "token", "tokens")
        )
    }
}

fn org_content(store: &Store, org: poph_types::OrgId) -> Result<Content, String> {
    Ok(Content {
        agents: count_agents(store, org)?,
        categories: count_all(
            |page| store.categories().list(org, page),
            |item| item.id.as_uuid(),
        )?,
        departments: count_all(
            |page| store.departments().list(org, page),
            |item| item.id.as_uuid(),
        )?,
        tokens: count_all(
            |page| store.tokens().list(org, page),
            |item| item.id.as_uuid(),
        )?,
    })
}

fn count_agents(store: &Store, org: poph_types::OrgId) -> Result<usize, String> {
    count_all(
        |page| store.agents().list(org, page),
        |item| item.id.as_uuid(),
    )
}

fn print_org(org: &Org, json: bool, message: &str, agents: Option<usize>) -> ExitCode {
    if json {
        let mut value = json_org(org);
        if let (Some(total), Value::Object(map)) = (agents, &mut value) {
            map.insert("agents_count".to_owned(), json!(total));
        }
        print_json(&json!({
            "report_version": 1,
            "org": value,
        }));
    } else {
        if !message.is_empty() {
            println!("{message}\n");
        }
        print!("{}", org_text(org, agents));
    }
    ExitCode::SUCCESS
}

fn json_org(org: &Org) -> Value {
    json!({
        "id": org.id.to_string(),
        "name": org.name,
        "slug": org.slug,
        "status": org.status.as_text(),
        "config": json_from_text(&org.config_json),
        "external_tenant_id": org.external_tenant_id,
        "version": org.version,
        "created_at": org.created_at,
        "updated_at": org.updated_at,
    })
}

fn org_text(org: &Org, agents: Option<usize>) -> String {
    let mut text = format!(
        "org {}\n  name: {}\n  slug: {}\n  status: {}\n",
        org.id,
        org.name,
        org.slug,
        status_label(org.status)
    );
    if let Some(total) = agents {
        text.push_str(&format!("  agents: {total}\n"));
    }
    text.push_str(&format!("  version: {}\n", org.version));
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_content_does_not_require_force() {
        let empty = Content {
            agents: 0,
            categories: 0,
            departments: 0,
            tokens: 0,
        };
        assert_eq!(empty.total(), 0);
        let with_category = Content {
            categories: 1,
            ..empty
        };
        assert_eq!(with_category.total(), 1);
        assert!(with_category.summary().contains("1 category"));
    }
}
