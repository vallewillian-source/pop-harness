use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Subcommand};
use poph_store::{Department, DepartmentChange, NewDepartment, Store};
use poph_types::{DepartmentId, OrgId};
use serde_json::{Value, json};

use crate::config;
use crate::support::{
    describe, failure, open_with_org, parse_id, parse_status, print_json, status_label,
    validate_limit, validate_text,
};

#[derive(Debug, Subcommand)]
pub enum DepartmentAction {
    #[command(about = "Creates a department in the org")]
    Create(CreateDepartment),
    #[command(about = "Lists the org departments (first page, by id)")]
    List(ListDepartments),
    #[command(about = "Shows a department")]
    Show(DepartmentReference),
    #[command(about = "Updates a department with `--if-match`")]
    Update(UpdateDepartment),
    #[command(
        about = "Deletes the department (agents and conversations that used it are left without it)"
    )]
    Delete(DepartmentReference),
}

#[derive(Debug, Args)]
pub struct CreateDepartment {
    #[arg(
        long,
        help = "Name (up to 120 characters; it cannot repeat in the org, case-insensitively)"
    )]
    pub name: String,

    #[arg(long, default_value = "", help = "Short description")]
    pub description: String,

    #[arg(long, help = "JSON output (stable format)")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ListDepartments {
    #[arg(
        long,
        default_value_t = 50,
        help = "How many departments to fetch (1 to 200)"
    )]
    pub limit: u32,

    #[arg(long, help = "JSON output (stable format)")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct DepartmentReference {
    #[arg(help = "Department id (UUID v7)")]
    pub department: String,

    #[arg(long, help = "JSON output (stable format)")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct UpdateDepartment {
    #[arg(help = "Department id (UUID v7)")]
    pub department: String,

    #[arg(long, help = "Version read with `show` (`If-Match`). Required")]
    pub if_match: u64,

    #[arg(long, help = "New name")]
    pub name: Option<String>,

    #[arg(long, help = "New description")]
    pub description: Option<String>,

    #[arg(long, help = "New status: `active`, `inactive` or `archived`")]
    pub status: Option<String>,

    #[arg(long, help = "JSON output (stable format)")]
    pub json: bool,
}

pub fn run(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    offline: bool,
    org: Option<&str>,
    action: DepartmentAction,
) -> ExitCode {
    let (store, org) = match open_with_org(flag, environment, offline, org) {
        Ok(pair) => pair,
        Err(error) => return failure(error),
    };
    match action {
        DepartmentAction::Create(args) => create(&store, org, args),
        DepartmentAction::List(args) => list(&store, org, args),
        DepartmentAction::Show(args) => show(&store, org, args),
        DepartmentAction::Update(args) => update(&store, org, args),
        DepartmentAction::Delete(args) => delete(&store, org, args),
    }
}

fn create(store: &Store, org: OrgId, args: CreateDepartment) -> ExitCode {
    let name = match validate_text("name", &args.name, 120) {
        Ok(name) => name,
        Err(error) => return failure(error),
    };
    let new_department = NewDepartment {
        name: name,
        description: args.description.trim().to_owned(),
    };
    match store.departments().create(org, new_department) {
        Ok(department) => output(&department, args.json, "department created"),
        Err(error) => failure(describe(&error)),
    }
}

fn list(store: &Store, org: OrgId, args: ListDepartments) -> ExitCode {
    let page = match validate_limit(args.limit) {
        Ok(page) => page,
        Err(error) => return failure(error),
    };
    match store.departments().list(org, page) {
        Ok(departments) => {
            if args.json {
                let items: Vec<Value> = departments.iter().map(json_department).collect();
                print_json(&json!({
                    "report_version": 1,
                    "org_id": org.to_string(),
                    "total": items.len(),
                    "departments": items,
                }));
            } else if departments.is_empty() {
                println!("No department in the org.");
            } else {
                for department in &departments {
                    println!(
                        "{}  {:<9} {}",
                        department.id,
                        status_label(department.status),
                        department.name
                    );
                }
                println!("\n{} departments.", departments.len());
            }
            ExitCode::SUCCESS
        }
        Err(error) => failure(describe(&error)),
    }
}

fn show(store: &Store, org: OrgId, args: DepartmentReference) -> ExitCode {
    let department = match parse_id::<DepartmentId>(&args.department).and_then(|id| {
        store
            .departments()
            .get(org, id)
            .map_err(|error| absence_message(error, &args.department))
    }) {
        Ok(department) => department,
        Err(error) => return failure(error),
    };
    output(&department, args.json, "")
}

fn update(store: &Store, org: OrgId, args: UpdateDepartment) -> ExitCode {
    let id: DepartmentId = match parse_id(&args.department) {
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
    let description = args.description.map(|text| text.trim().to_owned());
    if name.is_none() && description.is_none() && status.is_none() {
        return failure("nothing to change: pass --name, --description or --status");
    }
    let change = DepartmentChange {
        name: name,
        description: description,
        status,
    };
    match store.departments().update(org, id, args.if_match, change) {
        Ok(department) => output(&department, args.json, "department updated"),
        Err(error) => failure(describe(&error)),
    }
}

fn delete(store: &Store, org: OrgId, args: DepartmentReference) -> ExitCode {
    let id: DepartmentId = match parse_id(&args.department) {
        Ok(id) => id,
        Err(error) => return failure(error),
    };
    if let Err(error) = store.departments().get(org, id) {
        return failure(absence_message(error, &args.department));
    }
    match store.departments().delete(org, id) {
        Ok(()) => {
            if args.json {
                print_json(&json!({
                    "report_version": 1,
                    "org_id": org.to_string(),
                    "removido": true,
                    "department_id": id.to_string(),
                }));
            } else {
                println!(
                    "department {id} deleted (agents and conversations that used it are left without it)"
                );
            }
            ExitCode::SUCCESS
        }
        Err(error) => failure(describe(&error)),
    }
}

fn absence_message(error: poph_store::StoreError, text: &str) -> String {
    if error.is_not_found() {
        format!("no department `{text}` in this org")
    } else {
        describe(&error)
    }
}

fn output(department: &Department, json: bool, message: &str) -> ExitCode {
    if json {
        print_json(&json!({
            "report_version": 1,
            "org_id": department.org_id.to_string(),
            "department": json_department(department),
        }));
    } else {
        if !message.is_empty() {
            println!("{message}\n");
        }
        print!("{}", text_department(department));
    }
    ExitCode::SUCCESS
}

fn json_department(department: &Department) -> Value {
    json!({
        "id": department.id.to_string(),
        "org_id": department.org_id.to_string(),
        "name": department.name,
        "description": department.description,
        "status": department.status.as_text(),
        "version": department.version,
        "created_at": department.created_at,
        "updated_at": department.updated_at,
    })
}

fn text_department(department: &Department) -> String {
    format!(
        "department {}\n  name: {}\n  description: {}\n  status: {}\n  version: {}\n",
        department.id,
        department.name,
        if department.description.is_empty() {
            "-"
        } else {
            &department.description
        },
        status_label(department.status),
        department.version
    )
}
