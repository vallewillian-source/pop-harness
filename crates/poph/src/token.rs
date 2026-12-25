use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use clap::{Args, Subcommand};
use poph_store::{Audience, Level, Page, Store, TokenAdmin};
use poph_types::{AdminTokenId, OrgId};
use rand_core::{OsRng, RngCore};
use serde_json::{Value, json};

use crate::config;
use crate::support::{
    describe, failure, open_with_org, parse_id, print_json, validate_limit, validate_text,
};

const PREFIX: &str = "poph_";

pub const GLOBAL_PREFIX: &str = "pophg_";

#[derive(Debug, Subcommand)]
pub enum TokenAction {
    #[command(about = "Creates a token for the org. The value appears only in this output")]
    Create(CreateToken),
    #[command(about = "Lists the org tokens (without the value)")]
    List(ListTokens),
    #[command(about = "Shows an org token (without the value)")]
    Show(TokenRef),
    #[command(about = "Revokes the token: it stops working; the record stays for auditing")]
    Delete(TokenRef),
    #[command(
        about = "Generates a global token (for the configuration) and prints the value and the TOML block with the hash"
    )]
    Global(GenerateGlobal),
}

#[derive(Debug, Args)]
pub struct CreateToken {
    #[arg(
        long,
        help = "Label to recognise the token in the list (up to 80 characters)"
    )]
    pub label: String,

    #[arg(
        long,
        value_parser = ["read", "write", "admin"],
        help = "Access level of the token (absent means admin)"
    )]
    pub level: Option<String>,

    #[arg(
        long,
        default_value = "api",
        value_parser = ["api", "mcp"],
        help = "Audience of the token: api or mcp"
    )]
    pub audience: String,

    #[arg(
        long,
        help = "JSON output (stable format; the token value appears only here)"
    )]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ListTokens {
    #[arg(
        long,
        default_value_t = 50,
        help = "How many tokens to fetch (1 to 200)"
    )]
    pub limit: u32,

    #[arg(long, help = "JSON output (stable format)")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct TokenRef {
    #[arg(help = "Token id (UUID v7)")]
    pub token: String,

    #[arg(long, help = "JSON output (stable format)")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct GenerateGlobal {
    #[arg(
        long,
        default_value = "console",
        help = "Token label (appears in the audit)"
    )]
    pub label: String,

    #[arg(long, help = "JSON output (stable format)")]
    pub json: bool,

    #[arg(
        long,
        help = "Stores the token hash in managed.json (managed mode) instead of printing a TOML block"
    )]
    pub save: bool,
}

pub fn run(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    offline: bool,
    org: Option<&str>,
    action: TokenAction,
) -> ExitCode {
    if let TokenAction::Global(args) = action {
        return generate_global(args, flag, environment);
    }
    let (store, org) = match open_with_org(flag, environment, offline, org) {
        Ok(pair) => pair,
        Err(error) => return failure(error),
    };
    match action {
        TokenAction::Create(args) => create(&store, org, args),
        TokenAction::List(args) => list(&store, org, args),
        TokenAction::Show(args) => show(&store, org, args),
        TokenAction::Delete(args) => revoke(&store, org, args),
        TokenAction::Global(_) => unreachable!("handled above"),
    }
}

fn create(store: &Store, org: OrgId, args: CreateToken) -> ExitCode {
    let label = match validate_text("label", &args.label, 80) {
        Ok(label) => label,
        Err(error) => return failure(error),
    };
    let level = match args.level.as_deref() {
        None => None,
        Some("read") => Some(Level::Read),
        Some("write") => Some(Level::Write),
        Some("admin") => Some(Level::Admin),
        Some(other) => {
            return failure(format!("invalid level `{other}`: use read, write or admin"));
        }
    };
    let audience = match args.audience.as_str() {
        "api" => Audience::Api,
        "mcp" => Audience::Mcp,
        other => return failure(format!("invalid audience `{other}`: use api or mcp")),
    };
    let secret = generate_secret();
    let hash = match generate_hash(&secret) {
        Ok(hash) => hash,
        Err(error) => return failure(error),
    };
    match store
        .tokens()
        .create_with_access(Some(org), &label, &hash, level, audience)
    {
        Ok(record) => {
            let value = format!("{PREFIX}{}_{secret}", record.id);
            if args.json {
                print_json(&json!({
                    "report_version": 1,
                    "org_id": org.to_string(),
                    "token": token_json(&record),
                    "valor_do_token": value,
                    "aviso": "keep the value now: it is not shown again",
                }));
            } else {
                println!("token created for org {org}: {label}\n");
                println!("token value (shown only now):\n  {value}\n");
                println!(
                    "It is not stored in plain text. If you lose this value, revoke the token \
                     (`token delete`) and create another one."
                );
            }
            ExitCode::SUCCESS
        }
        Err(error) => failure(describe(&error)),
    }
}

fn generate_global(
    args: GenerateGlobal,
    flag: Option<PathBuf>,
    environment: &config::Environment,
) -> ExitCode {
    let label = match validate_text("label", &args.label, 80) {
        Ok(label) => label,
        Err(error) => return failure(error),
    };
    if args.save {
        return save_global(&args, &label, flag, environment);
    }
    let value = format!("{GLOBAL_PREFIX}{}", generate_secret());
    let hash = match generate_hash(&value) {
        Ok(hash) => hash,
        Err(error) => return failure(error),
    };
    let block =
        format!("[admin]\nglobal_tokens = [\n  {{ label = \"{label}\", hash = \"{hash}\" }},\n]\n");
    if args.json {
        print_json(&json!({
            "report_version": 1,
            "label": label,
            "valor_do_token": value,
            "hash": hash,
            "config_toml": block,
            "aviso": "keep the value now: the configuration keeps only the hash",
        }));
    } else {
        println!("global token generated: {label}\n");
        println!("token value (shown only now):\n  {value}\n");
        println!("Keep the configuration (the plain value is not in it):\n");
        println!("{block}");
        println!(
            "Paste the block into poph.toml and restart the server. A global token sees every \
             org; for a single-org token, use `poph token create --org ...`."
        );
    }
    ExitCode::SUCCESS
}

fn save_global(
    args: &GenerateGlobal,
    label: &str,
    flag: Option<PathBuf>,
    environment: &config::Environment,
) -> ExitCode {
    let folder = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let file = config::resolve_file(flag.as_deref(), environment, &folder);
    let configuration = match config::load(file.as_deref(), environment) {
        Ok(configuration) => configuration,
        Err(error) => return failure(format!("invalid configuration: {error}")),
    };
    let (value, path) =
        match crate::managed::save_global_token(&configuration.data.directory, label) {
            Ok(result) => result,
            Err(error) => return failure(error),
        };
    if args.json {
        print_json(&json!({
            "report_version": 1,
            "label": label,
            "token_value": value,
            "managed_file": path.display().to_string(),
            "notice": "keep the value now: it is not shown again; restart the server to accept it",
        }));
    } else {
        println!("global token generated: {label}\n");
        println!("token value (shown only now):\n  {value}\n");
        println!(
            "The hash was stored in {}. Restart the server to accept the new token.",
            path.display()
        );
    }
    ExitCode::SUCCESS
}

fn list(store: &Store, org: OrgId, args: ListTokens) -> ExitCode {
    let page: Page = match validate_limit(args.limit) {
        Ok(page) => page,
        Err(error) => return failure(error),
    };
    match store.tokens().list(org, page) {
        Ok(tokens) => {
            if args.json {
                let items: Vec<Value> = tokens.iter().map(token_json).collect();
                print_json(&json!({
                    "report_version": 1,
                    "org_id": org.to_string(),
                    "total": items.len(),
                    "tokens": items,
                }));
            } else if tokens.is_empty() {
                println!("No token in the org.");
            } else {
                for token in &tokens {
                    println!("{}", summary_line(token));
                }
                println!("\n{} token(s).", tokens.len());
            }
            ExitCode::SUCCESS
        }
        Err(error) => failure(describe(&error)),
    }
}

fn show(store: &Store, org: OrgId, args: TokenRef) -> ExitCode {
    let token = match fetch(store, org, &args.token) {
        Ok(token) => token,
        Err(error) => return failure(error),
    };
    if args.json {
        print_json(&json!({
            "report_version": 1,
            "org_id": org.to_string(),
            "token": token_json(&token),
            "valor_disponivel": false,
        }));
    } else {
        print!("{}", token_text(&token));
        println!("  value: not available (the value appears only at creation and is not stored)");
    }
    ExitCode::SUCCESS
}

fn revoke(store: &Store, org: OrgId, args: TokenRef) -> ExitCode {
    let token = match fetch(store, org, &args.token) {
        Ok(token) => token,
        Err(error) => return failure(error),
    };
    let already_revoked = token.revoked_at.is_some();
    if let Err(error) = store.tokens().revoke(org, token.id) {
        return failure(describe(&error));
    }
    if args.json {
        print_json(&json!({
            "report_version": 1,
            "org_id": org.to_string(),
            "token_id": token.id.to_string(),
            "revogado": true,
            "ja_estava_revogado": already_revoked,
        }));
    } else if already_revoked {
        println!("token {} was already revoked (nothing changed)", token.id);
    } else {
        println!(
            "token {} revoked: it no longer works. The record stays in the list for auditing.",
            token.id
        );
    }
    ExitCode::SUCCESS
}

fn fetch(store: &Store, org: OrgId, text: &str) -> Result<TokenAdmin, String> {
    let id: AdminTokenId = parse_id(text)?;
    match store.tokens().get(org, id) {
        Ok(token) => Ok(token),
        Err(error) if error.is_not_found() => Err(format!("no token `{text}` in this org")),
        Err(error) => Err(describe(&error)),
    }
}

pub(crate) fn generate_secret() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    let mut secret = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(secret, "{byte:02x}");
    }
    secret
}

pub(crate) fn generate_hash(value: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|error| format!("could not store the token securely: {error}"))
}

fn status(token: &TokenAdmin) -> &'static str {
    if token.revoked_at.is_some() {
        "revoked"
    } else {
        "active"
    }
}

fn level_text(token: &TokenAdmin) -> &'static str {
    token.access_level.map(Level::as_text).unwrap_or("admin")
}

fn token_json(token: &TokenAdmin) -> Value {
    json!({
        "id": token.id.to_string(),
        "org_id": token.org_id.map(|org| org.to_string()),
        "label": token.label,
        "status": if token.revoked_at.is_some() { "revoked" } else { "active" },
        "created_at": token.created_at,
        "revoked_at": token.revoked_at,
        "access_level": token.access_level.map(Level::as_text),
        "audience": token.audience.as_text(),
    })
}

fn summary_line(token: &TokenAdmin) -> String {
    format!(
        "{}  {:<9} {:<5} {:<3} {}",
        token.id,
        status(token),
        level_text(token),
        token.audience.as_text(),
        token.label
    )
}

fn token_text(token: &TokenAdmin) -> String {
    format!(
        "token {}\n  label: {}\n  status: {}\n  level: {}\n  audience: {}\n",
        token.id,
        token.label,
        status(token),
        level_text(token),
        token.audience.as_text()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_has_256_bits_in_hex() {
        let secret = generate_secret();
        assert_eq!(secret.len(), 64);
        assert!(
            secret
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        assert_ne!(
            generate_secret(),
            secret,
            "two secrets cannot come out equal"
        );
    }

    #[test]
    fn org_token_value_carries_uuid_and_secret() {
        let id = AdminTokenId::generate();
        let secret = generate_secret();
        let value = format!("{PREFIX}{id}_{secret}");
        let rest = value.strip_prefix(PREFIX).expect("prefix");
        let (uuid, secret_part) = rest.split_once('_').expect("two fields");
        assert_eq!(uuid, id.to_string());
        assert_eq!(secret_part, secret);
        assert_eq!(
            uuid.parse::<AdminTokenId>().expect("uuid v7 in the value"),
            id
        );
    }

    #[test]
    fn global_token_has_own_prefix() {
        let value = format!("{GLOBAL_PREFIX}{}", generate_secret());
        assert!(value.starts_with("pophg_"));
        assert!(!value.starts_with(PREFIX));
    }

    #[test]
    fn hash_is_argon2_with_salt_and_verifies_value() {
        use argon2::password_hash::PasswordVerifier;
        let value = generate_secret();
        let hash = generate_hash(&value).expect("hash");
        assert!(hash.starts_with("$argon2id$"), "hash: {hash}");
        assert!(
            !hash.contains(&value),
            "the hash cannot contain the plain value"
        );
        let parsed = argon2::password_hash::PasswordHash::new(&hash).expect("PHC format");
        assert!(
            Argon2::default()
                .verify_password(value.as_bytes(), &parsed)
                .is_ok()
        );
        assert!(
            Argon2::default()
                .verify_password(b"other", &parsed)
                .is_err()
        );
        assert_ne!(generate_hash(&value).unwrap(), hash);
    }
}
