use std::path::PathBuf;
use std::process::ExitCode;
use std::str::FromStr;

use poph_store::{Flow, Page, Status, Store, StoreError};
use poph_types::{AgentId, DomainError, FlowId, HarnessConfig, OrgId};
use serde_json::Value;

use crate::config;

pub fn require_offline(offline: bool) -> Result<(), String> {
    if offline {
        Ok(())
    } else {
        Err(
            "use `--offline`: for now these commands work directly on the database \
             (server mode does not exist yet)"
                .to_owned(),
        )
    }
}

pub fn open_store(
    flag: Option<PathBuf>,
    environment: &config::Environment,
) -> Result<Store, String> {
    let folder = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let file = config::resolve_file(flag.as_deref(), environment, &folder);
    let configuration = config::load(file.as_deref(), environment)
        .map_err(|error| format!("invalid configuration: {error}"))?;
    Store::open(&configuration).map_err(|error| format!("could not open the database: {error}"))
}

pub fn open_with_configuration(
    flag: Option<PathBuf>,
    environment: &config::Environment,
) -> Result<(Store, HarnessConfig), String> {
    let folder = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let file = config::resolve_file(flag.as_deref(), environment, &folder);
    let configuration = config::load(file.as_deref(), environment)
        .map_err(|error| format!("invalid configuration: {error}"))?;
    let store = Store::open(&configuration)
        .map_err(|error| format!("could not open the database: {error}"))?;
    Ok((store, configuration))
}

pub fn resolve_agent(store: &Store, org: OrgId, text: &str) -> Result<poph_store::Agent, String> {
    let found = if uuid::Uuid::parse_str(text).is_ok() {
        let id: AgentId = parse_id(text)?;
        store.agents().get(org, id)
    } else {
        store.agents().by_slug(org, text)
    };
    found.map_err(|error| {
        if error.is_not_found() {
            format!("no agent `{text}` in this org")
        } else {
            describe(&error)
        }
    })
}

pub fn resolve_flow(store: &Store, org: OrgId, text: &str) -> Result<Flow, String> {
    let found = if uuid::Uuid::parse_str(text).is_ok() {
        let id: FlowId = parse_id(text)?;
        store.flows().get(org, id).map(Some)
    } else {
        store.flows().by_slug(org, text)
    };
    match found {
        Ok(Some(flow)) => Ok(flow),
        Ok(None) => Err(format!("no flow `{text}` in this org")),
        Err(error) if error.is_not_found() => Err(format!("no flow `{text}` in this org")),
        Err(error) => Err(describe(&error)),
    }
}

pub fn parse_page(limit: u32, cursor: Option<&str>) -> Result<Page, String> {
    let mut page = validate_limit(limit)?;
    page.after = match cursor {
        None | Some("") => None,
        Some(text) => Some(uuid::Uuid::parse_str(text).map_err(|_| {
            "invalid cursor: use the `next_cursor` of the previous page".to_owned()
        })?),
    };
    Ok(page)
}

pub fn open_with_org(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    offline: bool,
    org: Option<&str>,
) -> Result<(Store, OrgId), String> {
    require_offline(offline)?;
    let text = org.ok_or_else(|| "pass --org with the org id (UUID v7) or slug".to_owned())?;
    let store = open_store(flag, environment)?;
    let id = resolve_org(&store, text)?;
    Ok((store, id))
}

pub fn resolve_org(store: &Store, text: &str) -> Result<OrgId, String> {
    if uuid::Uuid::parse_str(text).is_ok() {
        let id: OrgId = parse_id(text)?;
        return match store.orgs().get(id) {
            Ok(org) => Ok(org.id),
            Err(error) if error.is_not_found() => Err(format!("no org with id `{text}`")),
            Err(error) => Err(describe(&error)),
        };
    }
    match store.orgs().by_slug(text) {
        Ok(org) => Ok(org.id),
        Err(error) if error.is_not_found() => Err(format!("no org with slug `{text}`")),
        Err(error) => Err(describe(&error)),
    }
}

pub fn parse_id<T>(text: &str) -> Result<T, String>
where
    T: FromStr<Err = DomainError>,
{
    text.parse::<T>().map_err(|error| error.to_string())
}

pub fn describe(error: &StoreError) -> String {
    match error {
        StoreError::Domain(DomainError::VersionConflict {
            expected, current, ..
        }) => format!(
            "version mismatch: you sent version {expected}, but the record is at \
             version {current}. Read it again with `show` and retry with the current version"
        ),
        StoreError::Domain(DomainError::NotFound { entity, id }) => {
            format!("{entity} `{id}` does not exist in this org")
        }
        StoreError::Domain(DomainError::Validation { field, reason }) => {
            format!("{field}: {reason}")
        }
        StoreError::Domain(DomainError::Conflict { reason, .. }) => reason.clone(),
        StoreError::Domain(other) => other.to_string(),
        other => format!("could not write to the database: {other}"),
    }
}

pub fn parse_status(text: &str) -> Result<Status, String> {
    match text {
        "active" => Ok(Status::Active),
        "inactive" => Ok(Status::Inactive),
        "archived" => Ok(Status::Archived),
        other => Err(format!(
            "--status `{other}` is invalid: use active, inactive or archived"
        )),
    }
}

pub fn status_label(status: Status) -> &'static str {
    match status {
        Status::Active => "active",
        Status::Inactive => "inactive",
        Status::Archived => "archived",
    }
}

pub fn validate_text(field: &str, value: &str, max: usize) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(format!("{field} cannot be empty"));
    }
    if trimmed.chars().count() > max {
        return Err(format!("{field} is longer than {max} characters"));
    }
    Ok(trimmed.to_owned())
}

pub fn validate_limit(limit: u32) -> Result<Page, String> {
    if (1..=200).contains(&limit) {
        Ok(Page::with_limit(limit))
    } else {
        Err("--limit must be between 1 and 200".to_owned())
    }
}

pub fn count_all<T>(
    mut list: impl FnMut(Page) -> Result<Vec<T>, StoreError>,
    id_of: impl Fn(&T) -> uuid::Uuid,
) -> Result<usize, String> {
    let mut total = 0;
    let mut after = None;
    loop {
        let batch = list(Page { after, limit: 200 }).map_err(|error| describe(&error))?;
        total += batch.len();
        if batch.len() < 200 {
            return Ok(total);
        }
        after = batch.last().map(&id_of);
    }
}

pub fn validate_config_json(text: &str) -> Result<String, String> {
    match serde_json::from_str::<Value>(text) {
        Ok(value) if value.is_object() => Ok(text.to_owned()),
        _ => Err("--config-json must be a JSON object, for example {}".to_owned()),
    }
}

pub fn json_from_text(text: &str) -> Value {
    serde_json::from_str::<Value>(text).unwrap_or_else(|_| serde_json::json!({}))
}

pub fn print_json(value: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
    );
}

pub fn failure(message: impl AsRef<str>) -> ExitCode {
    eprintln!("{}", message.as_ref());
    ExitCode::from(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_accepts_only_database_texts() {
        assert_eq!(parse_status("active").unwrap(), Status::Active);
        assert_eq!(parse_status("inactive").unwrap(), Status::Inactive);
        assert_eq!(parse_status("archived").unwrap(), Status::Archived);
        let error = parse_status("ativo").unwrap_err();
        assert!(error.contains("active, inactive or archived"), "{error}");
    }

    #[test]
    fn required_text_rejects_empty_and_long() {
        assert_eq!(validate_text("name", "  Vendas  ", 10).unwrap(), "Vendas");
        assert!(
            validate_text("name", "   ", 10)
                .unwrap_err()
                .contains("cannot be empty")
        );
        let long = "x".repeat(11);
        assert!(
            validate_text("name", &long, 10)
                .unwrap_err()
                .contains("longer than 10")
        );
    }

    #[test]
    fn limit_stays_between_1_and_200() {
        assert!(validate_limit(0).is_err());
        assert!(validate_limit(201).is_err());
        assert_eq!(validate_limit(200).unwrap().limit, 200);
    }

    #[test]
    fn config_json_must_be_object() {
        assert!(validate_config_json("{}").is_ok());
        assert!(validate_config_json("[1]").is_err());
        assert!(validate_config_json("not json").is_err());
    }

    #[test]
    fn require_offline_rejects_without_flag() {
        assert!(require_offline(true).is_ok());
        assert!(require_offline(false).unwrap_err().contains("--offline"));
    }

    #[test]
    fn version_conflict_reports_both_versions() {
        let error = StoreError::Domain(DomainError::VersionConflict {
            entity: "product category",
            id: "x".to_owned(),
            expected: 2,
            current: 5,
        });
        let text = describe(&error);
        assert!(text.contains("sent version 2"), "{text}");
        assert!(text.contains("version 5"), "{text}");
    }
}
