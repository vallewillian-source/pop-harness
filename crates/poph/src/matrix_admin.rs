use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Args, Subcommand};
use poph_matrix::spaces::SpaceOrigin as StoredOrigin;
use poph_matrix::{
    Classification, DepartmentSpace, MatrixClient, MatrixModule, SpaceError, Spaces,
};
use poph_server::matrix_beginning::SpaceStorePort;
use poph_store::{NewAuditEntry, StateMatrixOrg, Store};
use poph_types::{DepartmentId, HarnessConfig, OrgId};
use serde_json::{Value, json};

use crate::config;
use crate::support::{describe, parse_id, print_json, require_offline, resolve_org};

pub const CONFLICT_EXIT: u8 = 3;

#[derive(Debug, Args)]
pub struct OutputArgs {
    #[arg(long, help = "JSON output (stable format, `versao_relatorio` = 1)")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct SpaceArgs {
    #[arg(
        long = "department",
        value_name = "ID",
        help = "Department of the space (org UUID v7 id). Without it, lists the org spaces"
    )]
    pub department: Option<String>,

    #[arg(
        long = "space",
        value_name = "ID_OR_ALIAS",
        help = "Space that already exists in Element: id `!…` or alias `#…`. Without it, the module creates the department space under its own alias. Only valid together with `--department`"
    )]
    pub space: Option<String>,

    #[arg(long, help = "JSON output (stable format, `versao_relatorio` = 1)")]
    pub json: bool,

    #[command(subcommand)]
    pub action: Option<SpaceAction>,
}

#[derive(Debug, Subcommand)]
pub enum SpaceAction {
    #[command(
        about = "Disables the department space: the row leaves the Harness; the room and the space stay in Element"
    )]
    Disable(DisableSpaceArgs),
}

#[derive(Debug, Args)]
pub struct DisableSpaceArgs {
    #[arg(
        long = "department",
        value_name = "ID",
        help = "Department whose space leaves the module (org UUID v7 id)"
    )]
    pub department: String,

    #[arg(long, help = "JSON output (stable format, `versao_relatorio` = 1)")]
    pub json: bool,
}

type CommandResult = Result<ExitCode, String>;

struct Context {
    store: Arc<Store>,
    org: OrgId,
    config: HarnessConfig,
}

fn open(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    offline: bool,
    org: Option<&str>,
) -> Result<Context, String> {
    require_offline(offline)?;
    let text = org.ok_or_else(|| "pass --org with the org id (UUID v7) or slug".to_owned())?;
    let folder = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let file = config::resolve_file(flag.as_deref(), environment, &folder);
    let config = config::load(file.as_deref(), environment)
        .map_err(|error| format!("invalid configuration: {error}"))?;
    let store =
        Store::open(&config).map_err(|error| format!("could not open the database: {error}"))?;
    let org = resolve_org(&store, text)?;
    Ok(Context {
        store: Arc::new(store),
        org,
        config,
    })
}

pub fn state(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    offline: bool,
    org: Option<&str>,
    args: &OutputArgs,
) -> ExitCode {
    let ctx = match open(flag, environment, offline, org) {
        Ok(ctx) => ctx,
        Err(message) => return error(&message),
    };
    respond(show_state(&ctx, args.json))
}

pub fn set_enabled(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    offline: bool,
    org: Option<&str>,
    enable: bool,
    args: &OutputArgs,
) -> ExitCode {
    let ctx = match open(flag, environment, offline, org) {
        Ok(ctx) => ctx,
        Err(message) => return error(&message),
    };
    respond(change_link(&ctx, enable, args.json))
}

pub fn space(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    offline: bool,
    org: Option<&str>,
    args: &SpaceArgs,
) -> ExitCode {
    let ctx = match open(flag, environment, offline, org) {
        Ok(ctx) => ctx,
        Err(message) => return error(&message),
    };
    let result = match (&args.action, &args.department) {
        (Some(SpaceAction::Disable(disable)), None) if args.space.is_none() => {
            disable_space(&ctx, &disable.department, disable.json)
        }
        (Some(_), _) => Err(
            "use `space disable --department <id>` alone: do not combine it with --department or --space"
                .to_owned(),
        ),
        (None, Some(department)) => {
            ensure_space(&ctx, department, args.space.as_deref(), args.json)
        }
        (None, None) if args.space.is_some() => {
            Err("--space is only valid together with --department (the space belongs to a department)".to_owned())
        }
        (None, None) => list_spaces(&ctx, args.json),
    };
    respond(result)
}

fn respond(result: CommandResult) -> ExitCode {
    match result {
        Ok(code) => code,
        Err(message) => error(&message),
    }
}

fn error(message: &str) -> ExitCode {
    eprintln!("error: {message}");
    ExitCode::from(1)
}

fn show_state(ctx: &Context, json: bool) -> CommandResult {
    let row = read(ctx.store.matrix().state(ctx.org))?;
    let cursors = read(ctx.store.matrix().read_cursors(ctx.org))?;
    let delay = read(
        ctx.store
            .matrix()
            .delay_of_messages(ctx.org, cursors.messages),
    )?;
    let age_s = delay
        .oldest_at
        .map(|created_at| ((ctx.store.now() - created_at).max(0) / 1000) as u64)
        .unwrap_or(0);
    let failures = read(ctx.store.matrix().count_failures(ctx.org))?;
    let last_failure = read(ctx.store.matrix().list_failures(ctx.org, 1))?
        .first()
        .map(|failure| failure.reason.clone());
    let slug = read(ctx.store.orgs().get(ctx.org))?.slug;

    if json {
        print_json(&json!({
            "versao_relatorio": 1,
            "org": slug,
            "ligado": row.linked,
            "corte_do_backfill_ms": row.linked_at,
            "versao": row.updated_at,
            "conectado": Value::Null,
            "atraso": { "mensagens": delay.pending, "idade_mais_antiga_s": age_s },
            "falhas_pendentes": failures,
            "ultima_falha": last_failure,
        }));
    } else {
        println!("Matrix module of org `{slug}`");
        println!("  enabled:                {}", yes_no(row.linked));
        println!(
            "  backfill cutoff:        {}",
            row.linked_at
                .map(data_utc)
                .unwrap_or_else(|| "never enabled".to_owned())
        );
        println!("  connected to Synapse:   unknown to the CLI (the probe runs in the server)");
        println!(
            "  pending to mirror:      {} message(s){}",
            delay.pending,
            if delay.pending > 0 {
                format!(", the oldest for {age_s} s")
            } else {
                String::new()
            }
        );
        println!("  isolated failures:      {failures}");
        println!(
            "  last failure reason:    {}",
            last_failure.as_deref().unwrap_or("none")
        );
    }
    Ok(ExitCode::SUCCESS)
}

#[derive(Debug)]
enum LinkError {
    VersionChanged,
    Other(String),
}

fn change_link(ctx: &Context, enable: bool, json: bool) -> CommandResult {
    let before = read(ctx.store.matrix().state(ctx.org))?;
    let expected = before.updated_at;
    match apply_link(ctx, enable, expected) {
        Ok(after) => {
            let slug = read(ctx.store.orgs().get(ctx.org))?.slug;
            if json {
                print_json(&json!({
                    "versao_relatorio": 1,
                    "org": slug,
                    "ligado": after.linked,
                    "corte_do_backfill_ms": after.linked_at,
                    "versao": after.updated_at,
                }));
            } else if enable {
                println!("Matrix module enabled in org `{slug}`.");
                println!(
                    "  backfill cutoff: {} (only what arrives from now on is mirrored)",
                    after.linked_at.map(data_utc).unwrap_or_default()
                );
                println!("  the server picks up the change on the next cycle, without restarting.");
            } else {
                println!("Matrix module disabled in org `{slug}`.");
                println!(
                    "  nothing was deleted: rooms and spaces stay in Element, and the backfill cutoff stays recorded."
                );
                println!("  the server picks up the change on the next cycle, without restarting.");
            }
            Ok(ExitCode::SUCCESS)
        }
        Err(LinkError::VersionChanged) => {
            eprintln!(
                "error: the module state changed between the read and the write (another process wrote at the same time). Nothing was changed: run `poph matrix state` and try again"
            );
            Ok(ExitCode::from(CONFLICT_EXIT))
        }
        Err(LinkError::Other(message)) => Err(message),
    }
}

fn apply_link(ctx: &Context, enable: bool, expected: i64) -> Result<StateMatrixOrg, LinkError> {
    let current = ctx
        .store
        .matrix()
        .state(ctx.org)
        .map_err(|error| LinkError::Other(describe(&error)))?;
    if current.updated_at != expected {
        return Err(LinkError::VersionChanged);
    }
    let after = if enable {
        ctx.store.matrix().enable(ctx.org)
    } else {
        ctx.store.matrix().disable(ctx.org)
    }
    .map_err(|error| LinkError::Other(describe(&error)))?;
    record_audit(ctx, "update", "matrix", ctx.org.to_string()).map_err(LinkError::Other)?;
    Ok(after)
}

fn list_spaces(ctx: &Context, json: bool) -> CommandResult {
    let slug = read(ctx.store.orgs().get(ctx.org))?.slug;
    let spaces = read(ctx.store.matrix().list_spaces(ctx.org))?;
    let mut items = Vec::new();
    for space in &spaces {
        let name = ctx
            .store
            .departments()
            .get(ctx.org, space.department)
            .ok()
            .map(|department| department.name);
        items.push((space, name));
    }
    if json {
        let listed: Vec<Value> = items
            .iter()
            .map(|(space, name)| {
                json!({
                    "departamento": space.department.to_string(),
                    "departamento_nome": name,
                    "espaco": space.room_id,
                    "alias": space.alias,
                    "origem": space.origin.as_text(),
                })
            })
            .collect();
        print_json(&json!({ "versao_relatorio": 1, "org": slug, "espacos": listed }));
    } else if items.is_empty() {
        println!("no department space in org `{slug}`.");
    } else {
        println!("department spaces of org `{slug}`: {}", items.len());
        for (space, name) in &items {
            println!(
                "  - {} → {} ({})",
                name.as_deref().unwrap_or("department without a name"),
                space.room_id,
                origin_description(space.origin.as_text())
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn ensure_space(
    ctx: &Context,
    department_text: &str,
    existing: Option<&str>,
    json: bool,
) -> CommandResult {
    let department_id: DepartmentId = parse_id(department_text)?;
    let department = read(ctx.store.departments().get(ctx.org, department_id))?;
    let existing = existing.map(str::trim).filter(|text| !text.is_empty());

    let module = match MatrixModule::prepare(ctx.config.matrix.clone()) {
        Ok(Some(module)) => module,
        Ok(None) => {
            return Err(
                "the Matrix module is not enabled in this configuration: set `habilitado = true` in the [matrix] section"
                    .to_owned(),
            );
        }
        Err(error) => return Err(error.to_string()),
    };
    let client = MatrixClient::from_parts(&module.config, &module.secrets).map_err(|_| {
        "could not build the connection to Synapse: check `homeserver_url` in the [matrix] section"
            .to_owned()
    })?;
    let spaces = Spaces::of_config(
        client,
        SpaceStorePort(Arc::clone(&ctx.store)),
        &module.config,
    )
    .map_err(|_| "could not build the spaces service: check the [matrix] section".to_owned())?;

    let target = DepartmentSpace {
        id: department.id,
        name: department.name.clone(),
    };
    let stored =
        run_async(spaces.ensure_space(ctx.org, &target, existing))?.map_err(space_message)?;
    record_audit(ctx, "update", "matrix_space", department.id.to_string())?;

    let origin = match stored.origin {
        StoredOrigin::Automatic => "auto",
        StoredOrigin::Linked => "linked",
    };
    if json {
        print_json(&json!({
            "versao_relatorio": 1,
            "departamento": department.id.to_string(),
            "departamento_nome": department.name,
            "espaco": stored.room_id,
            "alias": stored.alias,
            "origem": origin,
        }));
    } else {
        println!(
            "department space `{}`: {} ({})",
            department.name,
            stored.room_id,
            origin_description(origin)
        );
        println!("  alias: {}", stored.alias);
    }
    Ok(ExitCode::SUCCESS)
}

fn disable_space(ctx: &Context, department_text: &str, json: bool) -> CommandResult {
    let department_id: DepartmentId = parse_id(department_text)?;
    let department = read(ctx.store.departments().get(ctx.org, department_id))?;
    let disabled = read(ctx.store.matrix().disable_space(ctx.org, department.id))?;
    record_audit(ctx, "delete", "matrix_space", department.id.to_string())?;
    if json {
        print_json(&json!({
            "versao_relatorio": 1,
            "departamento": department.id.to_string(),
            "removido": disabled.removed,
            "salas_esquecidas": disabled.rooms_forgotten,
        }));
    } else if disabled.removed {
        println!(
            "department space `{}` disabled: {} room(s) are no longer registered in it.",
            department.name, disabled.rooms_forgotten
        );
        println!(
            "  nothing was deleted in Element. On the next conversation change of this department, the room is placed in the same space again."
        );
    } else {
        println!(
            "department `{}` had no space enabled: nothing to do.",
            department.name
        );
    }
    Ok(ExitCode::SUCCESS)
}

fn space_message(error: SpaceError) -> String {
    match error {
        SpaceError::WithoutPermission { what_is_missing } => what_is_missing,
        SpaceError::InvalidSpace { reason } => format!("invalid space informed: {reason}"),
        SpaceError::Internal { .. } => {
            "internal failure of the Matrix module while ensuring the space (a module defect, not an environment one)"
                .to_owned()
        }
        SpaceError::Armazenamento(_) => {
            "the Matrix module storage did not answer: try again".to_owned()
        }
        SpaceError::Call(call) => match call.classification() {
            Classification::Transient => {
                "Synapse did not answer: try again in a moment".to_owned()
            }
            Classification::Definitive => {
                "Synapse refused the space operation: check the informed space in Element"
                    .to_owned()
            }
        },
    }
}

fn run_async<F: std::future::Future>(future: F) -> Result<F::Output, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("could not start the runtime: {error}"))?;
    Ok(runtime.block_on(future))
}

fn origin_description(origin: &str) -> &'static str {
    match origin {
        "auto" | "automatico" => "created by the module",
        _ => "linked to a space that already existed in Element",
    }
}

fn read<T>(result: Result<T, poph_store::StoreError>) -> Result<T, String> {
    result.map_err(|error| describe(&error))
}

fn record_audit(ctx: &Context, action: &str, entity: &str, id: String) -> Result<(), String> {
    read(ctx.store.audit().register(
        Some(ctx.org),
        NewAuditEntry {
            actor_kind: "cli".into(),
            actor_id: None,
            action: action.into(),
            entity: entity.into(),
            entity_id: Some(id),
            detail_json: "{}".into(),
        },
    ))?;
    Ok(())
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

pub fn data_utc(ms: i64) -> String {
    let seconds = ms.div_euclid(1000);
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        rest / 3600,
        (rest % 3600) / 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use poph_store::NewOrg;
    use std::fs;

    #[test]
    fn data_utc_converts_zero_and_one_known_instant() {
        assert_eq!(data_utc(0), "1970-01-01 00:00 UTC");
        assert_eq!(data_utc(1_795_289_241_000), "2026-11-21 19:27 UTC");
        assert_eq!(data_utc(1_709_164_800_000), "2024-02-29 00:00 UTC");
    }

    #[test]
    fn enable_refuses_when_version_changed_and_writes_nothing() {
        let folder =
            std::env::temp_dir().join(format!("poph-matrix-admin-412-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("test folder");
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the test database");
        let org = store
            .orgs()
            .create(NewOrg {
                name: "Store".into(),
                slug: "loja-412".into(),
                config_json: "{}".into(),
            })
            .expect("creates the org");
        let ctx = Context {
            store: Arc::new(store),
            org: org.id,
            config: HarnessConfig::default(),
        };
        let current = ctx.store.matrix().state(org.id).expect("state").updated_at;

        let refused = apply_link(&ctx, true, current + 1);
        assert!(
            matches!(refused, Err(LinkError::VersionChanged)),
            "with an old version it must refuse: {refused:?}"
        );
        assert!(
            !ctx.store.matrix().state(org.id).expect("state").linked,
            "a refusal cannot have enabled the module"
        );

        let stored = apply_link(&ctx, true, current).expect("with the right version it writes");
        assert!(stored.linked);
        let _ = fs::remove_dir_all(&folder);
    }
}
