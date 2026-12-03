use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Subcommand};
use poph_matrix::{MatrixSecrets, VAR_AS_TOKEN, VAR_HS_TOKEN};
use poph_types::MatrixConfig;

use crate::config;
use crate::matrix_admin::{self, OutputArgs, SpaceArgs};

pub const DEFAULT_ID: &str = "poph-matrix";

pub const VAR_URL_AS: &str = "POPH_MATRIX_URL_AS";

pub const SHARED_ALIAS: &str = "#dep_.*";

#[derive(Debug, Subcommand)]
pub enum MatrixAction {
    #[command(
        about = "Generates (`--output`) or checks (`--verify`) the Application Service registration"
    )]
    Registration(RegistrationArgs),
    #[command(
        name = "state",
        about = "Module state in the org: enabled, backfill cutoff, lag, failures (`--offline --org`)"
    )]
    Status(OutputArgs),
    #[command(
        about = "Enables the module in the org; records the backfill cutoff the first time (`--offline --org`)"
    )]
    Enable(OutputArgs),
    #[command(
        about = "Disables the module in the org; keeps the cutoff and deletes nothing in Element (`--offline --org`)"
    )]
    Disable(OutputArgs),
    #[command(
        about = "Spaces per department: list, create or link (`--department`) and `disable` (`--offline --org`)"
    )]
    Space(SpaceArgs),
}

#[derive(Debug, Args)]
pub struct RegistrationArgs {
    #[arg(
        long = "output",
        value_name = "FILE",
        help = "File to generate, with 0600 permission. Refuses to overwrite without `--force`"
    )]
    pub output: Option<PathBuf>,

    #[arg(
        long = "verify",
        value_name = "FILE",
        help = "Existing file to check against the `[matrix]` section and the environment tokens"
    )]
    pub verify: Option<PathBuf>,

    #[arg(
        long,
        value_name = "BASE",
        help = "Address through which Synapse reaches the Harness (default: the `POPH_MATRIX_URL_AS` variable)"
    )]
    pub url: Option<String>,

    #[arg(long, value_name = "ID", default_value = DEFAULT_ID, help = "Application Service id in the registration (changes per instance in phase 3)")]
    pub id: String,

    #[arg(long = "force", help = "Overwrites the existing file")]
    pub force: bool,
}

pub fn run(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    offline: bool,
    org: Option<&str>,
    action: MatrixAction,
) -> ExitCode {
    match action {
        MatrixAction::Registration(args) => run_registration(flag, environment, args),
        MatrixAction::Status(args) => matrix_admin::state(flag, environment, offline, org, &args),
        MatrixAction::Enable(args) => {
            matrix_admin::set_enabled(flag, environment, offline, org, true, &args)
        }
        MatrixAction::Disable(args) => {
            matrix_admin::set_enabled(flag, environment, offline, org, false, &args)
        }
        MatrixAction::Space(args) => matrix_admin::space(flag, environment, offline, org, &args),
    }
}

fn run_registration(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    args: RegistrationArgs,
) -> ExitCode {
    match (args.output.as_deref(), args.verify.as_deref()) {
        (Some(_), Some(_)) => error("use --output (generate) or --verify (check), not both"),
        (None, None) => error("pass --output <file> to generate or --verify <file> to check"),
        (Some(target), None) => generate(flag, environment, &args, target),
        (None, Some(file)) => check(flag, environment, &args, file),
    }
}

fn generate(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    args: &RegistrationArgs,
    target: &Path,
) -> ExitCode {
    let (config, secrets) = match read_environment(flag, environment) {
        Ok(pair) => pair,
        Err(message) => return error(&message),
    };
    let url = match registration_url(args, environment, &config) {
        Ok(url) => url,
        Err(message) => return error(&message),
    };

    let text = yaml(&args.id, &url, &config.prefix, &secrets);

    if let Err(message) = write_registration(target, &text, args.force) {
        return error(&message);
    }

    println!(
        "Application Service registration written: {}",
        target.display()
    );
    println!("  id:               {}", args.id);
    println!("  url:              {url}");
    println!("  sender_localpart: {}", sender_localpart(&config.prefix));
    println!(
        "  namespaces:       @{}_.* e #{}_.* (exclusivos), {SHARED_ALIAS} (compartilhado)",
        config.prefix, config.prefix
    );
    println!("  rate_limited:     false");
    println!("  as_token:         [oculto]");
    println!("  hs_token:         [oculto]");
    println!("  permission:       0600");
    println!();
    println!(
        "Synapse only reads registrations on startup: restart the Synapse of this environment to load it."
    );
    ExitCode::SUCCESS
}

fn check(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    args: &RegistrationArgs,
    file: &Path,
) -> ExitCode {
    let (config, secrets) = match read_environment(flag, environment) {
        Ok(pair) => pair,
        Err(message) => return error(&message),
    };
    let url = match registration_url(args, environment, &config) {
        Ok(url) => url,
        Err(message) => return error(&message),
    };
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(reason) => {
            return error(&format!(
                "could not read the registration {}: {reason}",
                file.display()
            ));
        }
    };
    let parsed = match parse_registration(&text) {
        Ok(parsed) => parsed,
        Err(message) => {
            return error(&format!("{}: {message}", file.display()));
        }
    };

    let expected = ExpectedRegistration {
        url: &url,
        prefix: &config.prefix,
        secrets: &secrets,
    };
    let divergences = compare(&parsed, &expected);
    if !divergences.is_empty() {
        eprintln!(
            "{}: registration diverges from the current configuration:",
            file.display()
        );
        for divergence in &divergences {
            eprintln!("  {divergence}");
        }
        eprintln!(
            "\nGenerate it again with `poph matrix registration --output <file> --force` or adjust the [matrix] section."
        );
        return ExitCode::from(1);
    }

    println!("registration up to date: {}", file.display());
    println!("  url:              {url}");
    println!("  sender_localpart: {}", sender_localpart(&config.prefix));
    println!("  rate_limited:     false");
    println!("  tokens:           match the environment ([hidden])");
    ExitCode::SUCCESS
}

fn read_environment(
    flag: Option<PathBuf>,
    environment: &config::Environment,
) -> Result<(MatrixConfig, MatrixSecrets), String> {
    let directory = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let file = config::resolve_file(flag.as_deref(), environment, &directory);
    let config = config::load(file.as_deref(), environment).map_err(|error| error.to_string())?;
    let Some(section) = config.matrix.as_ref() else {
        return Err(
            "missing [matrix] section in the configuration: declare it in poph.toml (or through --config) before \
             generating the registration"
                .to_owned(),
        );
    };

    let mut effective = section.clone();
    effective.enabled = true;
    effective.validate().map_err(|error| error.to_string())?;
    let secrets = MatrixSecrets::of(|name| environment.get(name).cloned())
        .map_err(|error| error.to_string())?;
    Ok((effective, secrets))
}

fn registration_url(
    args: &RegistrationArgs,
    environment: &config::Environment,
    _config: &MatrixConfig,
) -> Result<String, String> {
    let raw = args
        .url
        .clone()
        .or_else(|| environment.get(VAR_URL_AS).cloned())
        .unwrap_or_default();
    let url = raw.trim().trim_end_matches('/');
    if url.is_empty() {
        return Err(format!(
            "pass the Harness url with --url (or set {VAR_URL_AS}): it is the address through which \
             Synapse reaches the Harness, e.g.: http://192.168.0.123:8080"
        ));
    }
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(
            "field url: use http:// or https:// at the start (the address through which Synapse reaches \
             the Harness)"
                .to_owned(),
        );
    }
    Ok(url.to_owned())
}

pub fn sender_localpart(prefix: &str) -> String {
    format!("{prefix}_as_bot")
}

pub fn yaml(id: &str, url: &str, prefix: &str, secrets: &MatrixSecrets) -> String {
    let mut text = String::new();
    text.push_str(
        "# ═══════════════════════════════════════════════════════════════════════════\n\
         # Matrix Application Service of the POP Harness — GENERATED FILE, NEVER VERSIONED.\n\
         #\n\
         # Generated by `poph matrix registration --output <file>` (MX-21). It carries both tokens of\n\
         # the Application Service: keep it with 0600 permission and do not copy it to the repository.\n\
         # Synapse only reads registrations on startup: restart Synapse to load changes.\n\
         # ═══════════════════════════════════════════════════════════════════════════\n",
    );
    text.push_str(&format!("id: {}\n", quote_scalar(id)));
    text.push_str(&format!("url: {}\n", quote_scalar(url)));
    text.push_str(&format!(
        "as_token: {}\n",
        quote_scalar(secrets.as_token.expose())
    ));
    text.push_str(&format!(
        "hs_token: {}\n",
        quote_scalar(secrets.hs_token.expose())
    ));

    text.push_str("rate_limited: false\n");
    text.push_str(&format!(
        "sender_localpart: {}\n",
        quote_scalar(&sender_localpart(prefix))
    ));
    text.push_str("namespaces:\n");
    text.push_str("  users:\n");
    text.push_str("    - exclusive: true\n");
    text.push_str(&format!(
        "      regex: {}\n",
        quote_scalar(&format!("@{prefix}_.*"))
    ));
    text.push_str("  aliases:\n");
    text.push_str("    - exclusive: true\n");
    text.push_str(&format!(
        "      regex: {}\n",
        quote_scalar(&format!("#{prefix}_.*"))
    ));
    text.push_str("    - exclusive: false\n");
    text.push_str(&format!("      regex: {}\n", quote_scalar(SHARED_ALIAS)));
    text.push_str("  rooms: []\n");
    text
}

fn quote_scalar(value: &str) -> String {
    let mut output = String::with_capacity(value.len() + 2);
    output.push('"');
    for character in value.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            other => output.push(other),
        }
    }
    output.push('"');
    output
}

fn write_registration(target: &Path, text: &str, force: bool) -> Result<(), String> {
    if target.exists() && !force {
        return Err(format!(
            "file {} already exists: use --force to overwrite",
            target.display()
        ));
    }
    let mut file = open_0600(target, force).map_err(|error| {
        format!(
            "could not create the registration {}: {error}",
            target.display()
        )
    })?;
    file.write_all(text.as_bytes()).map_err(|error| {
        format!(
            "could not write the registration {}: {error}",
            target.display()
        )
    })?;
    file.flush().map_err(|error| {
        format!(
            "could not finish writing the registration {}: {error}",
            target.display()
        )
    })?;
    Ok(())
}

#[cfg(unix)]
fn open_0600(target: &Path, force: bool) -> std::io::Result<fs::File> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    let mut options = fs::OpenOptions::new();
    options.write(true).mode(0o600);
    if force {
        options.create(true).truncate(true);
    } else {
        options.create_new(true);
    }
    let file = options.open(target)?;

    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    Ok(file)
}

#[cfg(not(unix))]
fn open_0600(target: &Path, force: bool) -> std::io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true);
    if force {
        options.create(true).truncate(true);
    } else {
        options.create_new(true);
    }
    options.open(target)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamespaceItem {
    pub exclusive: bool,

    pub regex: String,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ParsedRegistration {
    pub scalars: BTreeMap<String, String>,

    pub users: Vec<NamespaceItem>,

    pub aliases: Vec<NamespaceItem>,
}

pub fn parse_registration(text: &str) -> Result<ParsedRegistration, String> {
    #[derive(Default)]
    struct ReaderState {
        in_namespaces: bool,
        list: Option<&'static str>,
        item: Option<NamespaceItem>,
        exclusive_seen: bool,
    }

    fn finish_item(parsed: &mut ParsedRegistration, state: &mut ReaderState) -> Result<(), String> {
        let Some(item) = state.item.take() else {
            return Ok(());
        };
        if !state.exclusive_seen || item.regex.is_empty() {
            return Err(format!(
                "namespaces.{}: item without `exclusive` and `regex`",
                state.list.unwrap_or("?")
            ));
        }
        match state.list {
            Some("users") => parsed.users.push(item),
            Some("aliases") => parsed.aliases.push(item),
            _ => {}
        }
        state.exclusive_seen = false;
        Ok(())
    }

    let mut parsed = ParsedRegistration::default();
    let mut state = ReaderState::default();

    for (number, raw) in text.lines().enumerate() {
        let line = raw.trim_end();
        let content = line.trim();
        if content.is_empty() || content.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        let location = format!("line {}", number + 1);

        if indent == 0 {
            finish_item(&mut parsed, &mut state)?;
            let Some((key, value)) = content.split_once(':') else {
                return Err(format!(
                    "{location}: expected `key: value`, found `{content}`"
                ));
            };
            let key = key.trim();
            let value = value.trim();
            if key == "namespaces" {
                if !value.is_empty() {
                    return Err(format!("{location}: `namespaces` is not a scalar"));
                }
                state.in_namespaces = true;
                state.list = None;
                continue;
            }
            if value.is_empty() {
                return Err(format!("{location}: field `{key}` without a value"));
            }
            parsed
                .scalars
                .insert(key.to_owned(), unquote(value).to_owned());
            continue;
        }

        if !state.in_namespaces {
            return Err(format!("{location}: indented line outside `namespaces`"));
        }

        if indent == 2 {
            finish_item(&mut parsed, &mut state)?;
            let Some((key, _)) = content.split_once(':') else {
                return Err(format!(
                    "{location}: expected `users:`, `aliases:` or `rooms:`"
                ));
            };
            state.list = match key.trim() {
                "users" => Some("users"),
                "aliases" => Some("aliases"),
                "rooms" => None,
                other => {
                    return Err(format!(
                        "{location}: unknown namespaces `{other}` (expected users, aliases or rooms)"
                    ));
                }
            };
            continue;
        }

        if state.list.is_none() {
            return Err(format!("{location}: unexpected item in `namespaces.rooms`"));
        }

        if let Some(rest) = content.strip_prefix('-') {
            finish_item(&mut parsed, &mut state)?;
            let rest = rest.trim();
            if rest.is_empty() {
                state.item = Some(NamespaceItem {
                    exclusive: false,
                    regex: String::new(),
                });
                continue;
            }
            let Some((key, value)) = rest.split_once(':') else {
                return Err(format!("{location}: esperava `- exclusive: true|false`"));
            };
            let key = key.trim();
            let value = unquote(value.trim());
            let mut new = NamespaceItem {
                exclusive: false,
                regex: String::new(),
            };
            match key {
                "exclusive" => {
                    new.exclusive = parse_exclusivity(key, value, &location)?;
                    state.exclusive_seen = true;
                }
                "regex" => new.regex = value.to_owned(),
                other => {
                    return Err(format!(
                        "{location}: unknown key in the item: `{other}` (expected exclusive or regex)"
                    ));
                }
            }
            state.item = Some(new);
            continue;
        }

        let Some((key, value)) = content.split_once(':') else {
            return Err(format!("{location}: expected `regex: ...` inside the item"));
        };
        match key.trim() {
            "regex" => {
                let Some(item) = state.item.as_mut() else {
                    return Err(format!("{location}: `regex` without an item"));
                };
                item.regex = unquote(value.trim()).to_owned();
            }
            "exclusive" => {
                let exclusive = parse_exclusivity("exclusive", unquote(value.trim()), &location)?;
                let Some(item) = state.item.as_mut() else {
                    return Err(format!("{location}: `exclusive` without an item"));
                };
                item.exclusive = exclusive;
                state.exclusive_seen = true;
            }
            other => return Err(format!("{location}: unknown key in the item: `{other}`")),
        }
    }
    finish_item(&mut parsed, &mut state)?;
    if parsed.scalars.is_empty() {
        return Err("file without any registration field".to_owned());
    }
    Ok(parsed)
}

fn parse_exclusivity(key: &str, value: &str, location: &str) -> Result<bool, String> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        other => Err(format!(
            "{location}: `{key}` expected true or false, found `{other}`"
        )),
    }
}

fn unquote(value: &str) -> &str {
    let Some(without_opening_quote) = value.strip_prefix('"') else {
        return value;
    };
    without_opening_quote.strip_suffix('"').unwrap_or(value)
}

struct ExpectedRegistration<'a> {
    url: &'a str,
    prefix: &'a str,
    secrets: &'a MatrixSecrets,
}

fn compare(parsed: &ParsedRegistration, expected: &ExpectedRegistration<'_>) -> Vec<String> {
    let mut divergences = Vec::new();
    let mut compare_field = |field: &str, found: Option<&str>, expected_value: &str| match found {
        Some(found) if found == expected_value => {}
        Some(found) => divergences.push(format!(
            "field {field}: expected `{expected_value}`, found `{found}`"
        )),
        None => divergences.push(format!(
            "field {field}: missing (expected `{expected_value}`)"
        )),
    };

    compare_field(
        "url",
        parsed.scalars.get("url").map(String::as_str),
        expected.url,
    );
    compare_field(
        "sender_localpart",
        parsed.scalars.get("sender_localpart").map(String::as_str),
        &sender_localpart(expected.prefix),
    );
    compare_field(
        "rate_limited",
        parsed.scalars.get("rate_limited").map(String::as_str),
        "false",
    );
    compare_field("as_token", presence(parsed, "as_token"), "present");
    compare_field("hs_token", presence(parsed, "hs_token"), "present");

    for (field, in_file, in_environment) in [
        (
            "as_token",
            parsed.scalars.get("as_token"),
            Some(expected.secrets.as_token.expose().as_str()),
        ),
        (
            "hs_token",
            parsed.scalars.get("hs_token"),
            Some(expected.secrets.hs_token.expose().as_str()),
        ),
    ] {
        if let (Some(in_file), Some(in_environment)) = (in_file, in_environment)
            && in_file != in_environment
        {
            let variable = if field == "as_token" {
                VAR_AS_TOKEN
            } else {
                VAR_HS_TOKEN
            };
            divergences.push(format!(
                "field {field}: the file value differs from {variable} in the environment (generate it again)"
            ));
        }
    }

    let expected_user = NamespaceItem {
        exclusive: true,
        regex: format!("@{}_.*", expected.prefix),
    };
    if !parsed.users.contains(&expected_user) {
        divergences.push(format!(
            "field namespaces.users: missing the exclusive namespace `{}`",
            expected_user.regex
        ));
    }
    let expected_alias = NamespaceItem {
        exclusive: true,
        regex: format!("#{}_.*", expected.prefix),
    };
    if !parsed.aliases.contains(&expected_alias) {
        divergences.push(format!(
            "field namespaces.aliases: missing the exclusive namespace `{}`",
            expected_alias.regex
        ));
    }
    let shared_alias = NamespaceItem {
        exclusive: false,
        regex: SHARED_ALIAS.to_owned(),
    };
    if !parsed.aliases.contains(&shared_alias) {
        divergences.push(format!(
            "field namespaces.aliases: missing the shared alias `{SHARED_ALIAS}` with \
             `exclusive: false`"
        ));
    }
    divergences
}

fn presence<'a>(parsed: &'a ParsedRegistration, field: &str) -> Option<&'a str> {
    parsed
        .scalars
        .get(field)
        .map(String::as_str)
        .filter(|value| !value.trim().is_empty())
        .map(|_| "present")
}

fn error(message: &str) -> ExitCode {
    eprintln!("error: {message}");
    ExitCode::from(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use poph_types::Sensitive;

    const AS_TOKEN_CANARY: &str = "CANARY-MX21-AS-cannot-leak";
    const HS_TOKEN_CANARY: &str = "CANARY-MX21-HS-cannot-leak";

    fn secrets() -> MatrixSecrets {
        MatrixSecrets {
            as_token: Sensitive::new(AS_TOKEN_CANARY.to_owned()),
            hs_token: Sensitive::new(HS_TOKEN_CANARY.to_owned()),
        }
    }

    #[test]
    fn generated_yaml_round_trips_and_matches_configuration() {
        let text = yaml("poph-matrix", "http://192.168.0.123:8080", "ph", &secrets());
        let parsed = parse_registration(&text).expect("the generated yaml itself must be readable");
        assert_eq!(parsed.scalars["id"], "poph-matrix");
        assert_eq!(parsed.scalars["url"], "http://192.168.0.123:8080");
        assert_eq!(parsed.scalars["as_token"], AS_TOKEN_CANARY);
        assert_eq!(parsed.scalars["sender_localpart"], "ph_as_bot");
        assert_eq!(parsed.scalars["rate_limited"], "false");
        assert_eq!(
            parsed.users,
            vec![NamespaceItem {
                exclusive: true,
                regex: "@ph_.*".to_owned()
            }]
        );
        assert_eq!(
            parsed.aliases,
            vec![
                NamespaceItem {
                    exclusive: true,
                    regex: "#ph_.*".to_owned()
                },
                NamespaceItem {
                    exclusive: false,
                    regex: "#dep_.*".to_owned()
                }
            ]
        );

        let expected = ExpectedRegistration {
            url: "http://192.168.0.123:8080",
            prefix: "ph",
            secrets: &secrets(),
        };
        assert!(compare(&parsed, &expected).is_empty());
    }

    #[test]
    fn prefix_mismatch_reports_namespaces_and_sender() {
        let text = yaml("poph-matrix", "http://h:1", "wa", &secrets());
        let parsed = parse_registration(&text).expect("readable");
        let expected = ExpectedRegistration {
            url: "http://h:1",
            prefix: "ph",
            secrets: &secrets(),
        };
        let divergences = compare(&parsed, &expected);
        let divergence_text = divergences.join("\n");
        assert!(divergence_text.contains("field sender_localpart"));
        assert!(divergence_text.contains("field namespaces.users"));
        assert!(divergence_text.contains("field namespaces.aliases"));
    }

    #[test]
    fn token_values_are_absent_from_divergences() {
        let text = yaml("poph-matrix", "http://other:2", "ph", &secrets());
        let parsed = parse_registration(&text).expect("readable");
        let other_secrets = MatrixSecrets {
            as_token: Sensitive::new("as-token-different".to_owned()),
            hs_token: Sensitive::new("hs-token-different".to_owned()),
        };
        let expected = ExpectedRegistration {
            url: "http://expected:1",
            prefix: "ph",
            secrets: &other_secrets,
        };
        let divergences = compare(&parsed, &expected).join("\n");
        assert!(divergences.contains("field url"));
        assert!(divergences.contains(VAR_AS_TOKEN));
        assert!(divergences.contains(VAR_HS_TOKEN));
        for canary in [
            AS_TOKEN_CANARY,
            HS_TOKEN_CANARY,
            "as-token-different",
            "hs-token-different",
        ] {
            assert!(
                !divergences.contains(canary),
                "the token value cannot appear: {divergences}"
            );
        }
    }

    #[test]
    fn parser_rejects_unsupported_format() {
        for (text, excerpt) in [
            ("id: x\nwithout colon\n", "line 2"),
            (
                "id: x\nnamespaces:\n  users:\n    - regex: \"@ph_.*\"\n",
                "without `exclusive`",
            ),
            ("id: x\nnamespaces:\n  outro: []\n", "unknown namespaces"),
            (
                "id: x\nnamespaces:\n  users:\n    - exclusive: talvez\n",
                "expected true or false",
            ),
        ] {
            let error = parse_registration(text).expect_err("should refuse");
            assert!(error.contains(excerpt), "message: {error}");
        }
    }

    #[test]
    fn parser_accepts_mx01_template_with_comments() {
        let text = r##"# comment
id: poph-matrix-dev
url: "http://192.168.0.123:18010/matrix"
as_token: "abc"
hs_token: "def"
rate_limited: false
sender_localpart: ph_as_bot
namespaces:
  users:
    - exclusive: true
      regex: "@ph_.*"
  aliases:
    - exclusive: true
      regex: "#ph_.*"
    - exclusive: false
      regex: "#dep_.*"
  rooms: []
"##;
        let parsed = parse_registration(text).expect("MX-01 template must be readable");
        assert_eq!(parsed.users.len(), 1);
        assert_eq!(parsed.aliases.len(), 2);
        assert_eq!(parsed.scalars["url"], "http://192.168.0.123:18010/matrix");
    }

    #[test]
    fn quoted_scalars_escape_quotes_and_backslashes() {
        assert_eq!(quote_scalar("a\"b\\c"), "\"a\\\"b\\\\c\"");
    }
}
