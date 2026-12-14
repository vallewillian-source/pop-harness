use std::sync::Arc;

use poph_core::llm::Tool;
use poph_store::{LibraryFile, NewOutboxItem, Page, Store};
use poph_types::{AgentId, FileId, OrgId, PromptLocale};
use serde_json::{Value, json};

use crate::locales::ToolsText;
use crate::turn::{DefaultRegistry, InternalTool, ToolContext, ToolFuture};

pub const NAME_TOOL: &str = "enviar_arquivo";

pub const LIMIT_LISTING: u32 = 60;

const SEQ_BASE: u32 = 1;
const ATTEMPTS_SEQ: u32 = 8;

pub struct SendFile {
    store: Arc<Store>,
}

impl SendFile {
    pub fn create(store: Arc<Store>) -> Arc<dyn InternalTool> {
        Arc::new(Self { store })
    }
}

pub fn register(base: DefaultRegistry, store: Arc<Store>) -> DefaultRegistry {
    base.with(SendFile::create(store))
}

pub fn attach_library(
    offered: &mut Vec<Tool>,
    store: &Store,
    org: OrgId,
    agent: AgentId,
    locale: PromptLocale,
) {
    let Some(position) = offered.iter().position(|tool| tool.name == NAME_TOOL) else {
        return;
    };
    let total = match store.library().count_rows(org, agent) {
        Ok(total) => total,
        Err(_) => return,
    };
    if total == 0 {
        offered.retain(|tool| tool.name != NAME_TOOL);
        return;
    }
    let files = match store
        .library()
        .list(org, agent, Page::with_limit(LIMIT_LISTING))
    {
        Ok(files) => files,
        Err(_) => return,
    };
    offered[position]
        .description
        .push_str(&listing(&files, total, locale));
}

fn parameters_for(locale: PromptLocale) -> Value {
    let text = ToolsText::of(locale);
    json!({
        "type": "object",
        "properties": {
            "id": {
                "type": "string",
                "description": text.send_file_parameter_id
            }
        },
        "required": ["id"],
        "additionalProperties": false
    })
}

fn listing(files: &[LibraryFile], total: u64, locale: PromptLocale) -> String {
    let text = ToolsText::of(locale);
    let mut output = String::from(text.library_listing_header);
    for file in files {
        output.push_str(&format!(
            "- {} — {} ({}, {})",
            file.id,
            clean(&file.name),
            clean(&file.mime),
            size_readable(file.size_bytes)
        ));
        let description = clean(file.description.trim());
        if !description.is_empty() {
            output.push_str(&format!(": {description}"));
        }
        output.push('\n');
    }
    if total > files.len() as u64 {
        output.push_str(&fill(
            text.library_showing,
            &[&files.len().to_string(), &total.to_string()],
        ));
    }
    output
}

fn fill(template: &str, args: &[&str]) -> String {
    let mut output = String::with_capacity(template.len() + 32);
    let mut rest = template;
    for arg in args {
        match rest.split_once("{}") {
            Some((head, tail)) => {
                output.push_str(head);
                output.push_str(arg);
                rest = tail;
            }
            None => break,
        }
    }
    output.push_str(rest);
    output
}

impl InternalTool for SendFile {
    fn name(&self) -> &'static str {
        NAME_TOOL
    }

    fn description(&self) -> &'static str {
        ToolsText::of(PromptLocale::En).send_file_description
    }

    fn parameters(&self) -> Value {
        parameters_for(PromptLocale::En)
    }

    fn definition(&self, locale: PromptLocale) -> Tool {
        Tool {
            name: NAME_TOOL.to_owned(),
            description: ToolsText::of(locale).send_file_description.to_owned(),
            parameters: parameters_for(locale),
        }
    }

    fn run(&self, context: ToolContext, arguments: Value) -> ToolFuture {
        let store = Arc::clone(&self.store);
        Box::pin(async move { run(&store, &context, &arguments) })
    }
}

fn run(store: &Store, context: &ToolContext, arguments: &Value) -> Result<String, String> {
    let text = ToolsText::of(context.locale);
    refuse_fields(arguments, text)?;
    let id = file_id(arguments, text)?;
    let file = store
        .library()
        .get(context.org, context.agent, id)
        .map_err(|error| text_error(&error, text))?;

    let seq = seq_file(id);
    let payload = json!({
        "blob_ref": file.blob_path.clone(),
        "file_id": file.id.to_string(),
        "name": file.name.clone(),
        "mime": file.mime.clone(),
        "size_bytes": file.size_bytes,
        "sha256": file.sha256.clone(),
    })
    .to_string();
    let enqueue =
        enqueue(store, context, seq, &payload, id).map_err(|error| text_error(&error, text))?;
    let situation = if enqueue {
        text.file_queued
    } else {
        text.file_already_queued
    };
    Ok(fill(
        text.file_result,
        &[
            situation,
            &clean(&file.name),
            &clean(&file.mime),
            &size_readable(file.size_bytes),
        ],
    ))
}

fn enqueue(
    store: &Store,
    context: &ToolContext,
    seq_initial: u32,
    payload: &str,
    id: FileId,
) -> Result<bool, poph_store::StoreError> {
    let mut seq = seq_initial;
    for _ in 0..ATTEMPTS_SEQ {
        let (new, item) = store.outbox().enqueue(
            context.org,
            NewOutboxItem {
                conversation_id: context.conversation,
                turn_id: context.turn,
                seq,
                kind: "file".to_owned(),
                content_json: payload.to_owned(),
            },
        )?;
        if new {
            return Ok(true);
        }
        if file_item(&item.content_json) == Some(id) {
            return Ok(false);
        }
        seq = seq.saturating_add(1);
    }
    Ok(false)
}

fn file_item(content_json: &str) -> Option<FileId> {
    let value: Value = serde_json::from_str(content_json).ok()?;
    value.get("file_id")?.as_str()?.parse().ok()
}

fn seq_file(id: FileId) -> u32 {
    let mut hash: u32 = 2_166_136_261;
    for byte in id.to_string().bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    SEQ_BASE.wrapping_add(hash % 1_000_000_000)
}

fn refuse_fields(arguments: &Value, text: &ToolsText) -> Result<(), String> {
    let map = match arguments {
        Value::Null => return Ok(()),
        Value::Object(map) => map,
        _ => return Err(text.arguments_object.to_owned()),
    };
    for key in map.keys() {
        if key != "id" {
            return Err(fill(text.file_unknown_key, &[key]));
        }
    }
    Ok(())
}

fn file_id(arguments: &Value, text: &ToolsText) -> Result<FileId, String> {
    let value = arguments
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| text.file_id_required.to_owned())?;
    value
        .parse::<FileId>()
        .map_err(|_| text.file_id_invalid.to_owned())
}

fn text_error(error: &poph_store::StoreError, text: &ToolsText) -> String {
    match error {
        poph_store::StoreError::Domain(poph_types::DomainError::NotFound { .. }) => {
            text.file_missing.to_owned()
        }
        poph_store::StoreError::Domain(poph_types::DomainError::Validation { field, reason }) => {
            format!("error: {field}: {reason}.")
        }
        _ => text.file_prepare_failure.to_owned(),
    }
}

fn clean(text: &str) -> String {
    text.replace('<', "‹").replace('>', "›")
}

pub fn size_readable(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * 1024;
    if bytes >= MB {
        format!("{:.1} MB", bytes as f64 / MB as f64).replace('.', ",")
    } else if bytes >= KB {
        format!("{:.1} KB", bytes as f64 / KB as f64).replace('.', ",")
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequencia_stable_by_file() {
        let id = FileId::generate();
        assert_eq!(seq_file(id), seq_file(id));
        assert!(seq_file(id) >= SEQ_BASE);
        assert_ne!(seq_file(id), seq_file(FileId::generate()));
    }

    #[test]
    fn refusal_argument_alem_id() {
        let text = ToolsText::of(PromptLocale::En);
        assert!(refuse_fields(&json!({"id": "x"}), text).is_ok());
        let error = refuse_fields(&json!({"id": "x", "caminho": "/etc/passwd"}), text).unwrap_err();
        assert!(error.contains("does not exist in this tool"), "{error}");
    }

    #[test]
    fn id_required_v7() {
        let text = ToolsText::of(PromptLocale::En);
        assert!(file_id(&json!({}), text).is_err());
        assert!(file_id(&json!({"id": "   "}), text).is_err());
        assert!(file_id(&json!({"id": "not a uuid"}), text).is_err());
        let id = FileId::generate();
        assert_eq!(file_id(&json!({"id": id.to_string()}), text).unwrap(), id);
    }

    #[test]
    fn size_in_unit_readable() {
        assert_eq!(size_readable(512), "512 B");
        assert_eq!(size_readable(4_410), "4,3 KB");
        assert_eq!(size_readable(16 * 1024 * 1024), "16,0 MB");
    }

    #[test]
    fn listing_shows_id_name_description() {
        let file = LibraryFile {
            id: FileId::generate(),
            org_id: OrgId::generate(),
            agent_id: AgentId::generate(),
            name: "catalog.pdf".to_owned(),
            description: "service catalog".to_owned(),
            mime: "application/pdf".to_owned(),
            size_bytes: 2048,
            sha256: "a".repeat(64),
            blob_path: "org/abc".to_owned(),
            created_at: 0,
        };
        let text = listing(std::slice::from_ref(&file), 3, PromptLocale::En);
        assert!(text.contains(&file.id.to_string()));
        assert!(text.contains("catalog.pdf"));
        assert!(text.contains("service catalog"));
        assert!(text.contains("showing 1 of 3"));
    }

    #[test]
    fn le_file_item_of_output() {
        let id = FileId::generate();
        let payload = json!({"blob_ref": "org/x", "file_id": id.to_string()}).to_string();
        assert_eq!(file_item(&payload), Some(id));
        assert_eq!(file_item("{}"), None);
        assert_eq!(file_item("not json"), None);
    }
}
