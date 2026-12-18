use std::path::PathBuf;

#[cfg(not(test))]
use std::env;
#[cfg(not(test))]
use std::fs;
#[cfg(not(test))]
use std::path::Path;

use poph_store::{FilterConversations, NewDeviceMessage, Origin, Page, Store, StoreError};
use poph_types::{AgentId, IntegrationId, OrgId};

const PHONE_FIELD: &str = "phone";

#[cfg(not(test))]
fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = data_paths().and_then(|paths| run_with(&args, paths));
    if let Err(message) = result {
        eprintln!("seed_self_fixture: {message}");
        std::process::exit(1);
    }
}

pub fn run_with(args: &[String], paths: (PathBuf, PathBuf)) -> Result<(), String> {
    let (org, integration, peer, external_id, nonce, cleanup) = match args {
        [org, integration, peer, external_id, nonce] => (
            org.clone(),
            integration.clone(),
            peer.clone(),
            external_id.clone(),
            nonce.clone(),
            false,
        ),
        [org, integration, peer, external_id, flag, nonce] if flag == "--cleanup-sim" => (
            org.clone(),
            integration.clone(),
            peer.clone(),
            external_id.clone(),
            nonce.clone(),
            true,
        ),
        _ => {
            return Err(
                "usage: seed_self_fixture <org> <integration> <peer_digits> <external_id> <nonce>\n\
                 \x20      seed_self_fixture <org> <integration> <peer_digits> <external_id> \
                 --cleanup-sim <nonce>"
                    .to_owned(),
            );
        }
    };
    let org: OrgId = org
        .trim()
        .parse()
        .map_err(|_| "invalid org id".to_owned())?;
    let integration: IntegrationId = integration
        .trim()
        .parse()
        .map_err(|_| "invalid integration id".to_owned())?;
    let peer = digits_exactly(&peer)?;
    let external_id = external_id.trim().to_owned();
    if external_id.is_empty() {
        return Err("the external id cannot be empty".to_owned());
    }
    let nonce = safe_nonce(&nonce)?;
    let (harness, rag) = paths;
    let store = Store::open_at(&harness, &rag).map_err(store_error)?;
    let agent = check_integration(&store, org, integration, &peer)?;
    if cleanup {
        let cleanup = store
            .reactions()
            .cleanup_simulated(org, integration, &external_id, &format!("SIM-{nonce}-"))
            .map_err(store_error)?;
        println!(
            "cleanup events={} pending={} reactions={}",
            cleanup.events, cleanup.pending, cleanup.reactions
        );
        return Ok(());
    }
    let expected = format!("POP reactions test {nonce} - safe to ignore");
    check_conversation(&store, org, integration, &peer, &external_id, &expected)?;
    let received = store
        .inbox()
        .receive_from_device(
            org,
            NewDeviceMessage {
                integration_id: integration,
                agent_id: agent,
                routing: poph_store::InboundRouting::Assistant,
                channel: "whatsapp".to_owned(),
                peer,
                external_id,
                text: expected,
            },
        )
        .map_err(store_error)?;
    println!(
        "org={} integration={} conversation={} message={} situation={}",
        org,
        integration,
        received.conversation,
        received.message.id,
        situation(&received.situation)
    );
    Ok(())
}

fn situation(received: &poph_store::Received) -> &'static str {
    match received {
        poph_store::Received::New => "new",
        poph_store::Received::Duplicate => "duplicate",
    }
}

fn store_error(error: StoreError) -> String {
    error.to_string()
}

fn digits_exactly(value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("the peer must be the number digits only".to_owned());
    }
    Ok(value.to_owned())
}

fn safe_nonce(value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty()
        || value.len() > 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return Err("the nonce must have 1 to 64 ASCII letters, digits or dashes".to_owned());
    }
    Ok(value.to_owned())
}

fn check_integration(
    store: &Store,
    org: OrgId,
    integration: IntegrationId,
    peer: &str,
) -> Result<AgentId, String> {
    let channel = store
        .channel_integration(org, integration)
        .map_err(store_error)?
        .ok_or_else(|| "the integration is not in this organization".to_owned())?;
    if channel.kind != "whatsapp" {
        return Err("the integration is not a WhatsApp one".to_owned());
    }
    let admin = store
        .get_integration(org, channel.agent_id, integration)
        .map_err(store_error)?;
    if admin.status == "archived" {
        return Err("the integration is archived".to_owned());
    }
    if admin.connection_state != "connected" {
        return Err("the integration is not connected".to_owned());
    }
    let stored = admin
        .configuration
        .get(PHONE_FIELD)
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let digits: String = stored.chars().filter(char::is_ascii_digit).collect();
    if digits != peer {
        return Err("the peer is not the number stored in the integration".to_owned());
    }
    Ok(channel.agent_id)
}

fn check_conversation(
    store: &Store,
    org: OrgId,
    integration: IntegrationId,
    peer: &str,
    external_id: &str,
    expected: &str,
) -> Result<(), String> {
    let filter = FilterConversations {
        external_peer: Some(peer.to_owned()),
        ..FilterConversations::default()
    };
    let conversations = store
        .conversations()
        .list_filter(org, &filter, Page::with_limit(200))
        .map_err(store_error)?;
    for conversation in conversations {
        if conversation.channel != "whatsapp" || conversation.integration_id != Some(integration) {
            continue;
        }
        let total = store
            .messages()
            .count_rows(org, conversation.id)
            .map_err(store_error)?;
        if total > 200 {
            return Err("the conversation holds too many messages to verify".to_owned());
        }
        let messages = store
            .messages()
            .list(org, conversation.id, Page::with_limit(200))
            .map_err(store_error)?;
        for message in messages {
            let ours = message.origin == Origin::Device
                && message.external_id.as_deref() == Some(external_id)
                && message.text == expected;
            if !ours {
                return Err("the conversation for that peer already holds other content".to_owned());
            }
        }
    }
    Ok(())
}

#[cfg(not(test))]
fn data_paths() -> Result<(PathBuf, PathBuf), String> {
    if let Ok(directory) = env::var("POPH_DATA_DIRECTORY") {
        let directory = directory.trim();
        if !directory.is_empty() {
            let directory = PathBuf::from(directory);
            return Ok((directory.join("harness.db"), directory.join("rag.db")));
        }
    }
    let config = env::var("POPH_CONFIG").map_err(|_| {
        "set POPH_CONFIG to the configuration file or POPH_DATA_DIRECTORY to the data folder"
            .to_owned()
    })?;
    let config = PathBuf::from(config.trim());
    let base = config
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let text = fs::read_to_string(&config)
        .map_err(|error| format!("could not read POPH_CONFIG: {error}"))?;
    let data = data_section(&text)?;
    let directory = data
        .directory
        .as_deref()
        .map(|value| resolve(base, value))
        .ok_or_else(|| "POPH_CONFIG has no data directory".to_owned())?;
    let harness = data
        .harness_db
        .as_deref()
        .map(|value| resolve(base, value))
        .unwrap_or_else(|| directory.join("harness.db"));
    let rag = data
        .rag_db
        .as_deref()
        .map(|value| resolve(base, value))
        .unwrap_or_else(|| directory.join("rag.db"));
    Ok((harness, rag))
}

#[cfg(not(test))]
fn resolve(base: &Path, value: &str) -> PathBuf {
    let path = PathBuf::from(value);
    if path.is_absolute() {
        path
    } else {
        base.join(path)
    }
}

#[cfg(not(test))]
#[derive(Default)]
struct DataSection {
    directory: Option<String>,
    harness_db: Option<String>,
    rag_db: Option<String>,
}

#[cfg(not(test))]
fn data_section(text: &str) -> Result<DataSection, String> {
    let mut section = String::new();
    let mut data = DataSection::default();
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_owned();
            continue;
        }
        if section != "data" {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if !matches!(key, "directory" | "harness_db" | "rag_db") {
            continue;
        }
        let value = toml_string(value.trim())
            .ok_or_else(|| format!("the data.{key} value in POPH_CONFIG is not a plain string"))?;
        match key {
            "directory" => data.directory = Some(value),
            "harness_db" => data.harness_db = Some(value),
            _ => data.rag_db = Some(value),
        }
    }
    Ok(data)
}

#[cfg(not(test))]
fn toml_string(value: &str) -> Option<String> {
    let first = value.chars().next()?;
    if first != '"' && first != '\'' {
        return None;
    }
    if value.len() < 2 || !value.ends_with(first) {
        return None;
    }
    Some(value[first.len_utf8()..value.len() - first.len_utf8()].to_owned())
}
