use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use poph_files::FileConfig;
use poph_files::document::FILL_SUBCOMMAND;
use poph_store::{
    Direction, FlowRevisionDocument, NewChannelAttachment, NewMessage, NewOutboxItem, Origin, Role,
    Store, StoreError,
};
use poph_types::config::DocumentsConfig;
use poph_types::{AgentId, ConversationId, EffectId, OrgId, PromptLocale, TurnId};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::document_links::{generate_code, hash_code};
use crate::document_text::format_document_values;
use crate::flow_effects::DeliveryFailure;

const EXTRACTOR_POLL: Duration = Duration::from_millis(5);
const MAX_EXTRACTOR_OUTPUT: u64 = 4 * 1024 * 1024;
const DOCUMENT_MIME: &str = "application/pdf";
const MILLIS_PER_DAY: i64 = 86_400_000;

pub const NO_FILE_CHANNEL_REASON: &str = "the channel does not accept file delivery (no `file_out` capability) and no public document link is available (`[documents] public_base_url`)";

pub const NO_PUBLIC_BASE_REASON: &str =
    "the document link cannot be sent: configure `[documents] public_base_url`";

#[derive(Debug, Deserialize)]
pub struct SendDocumentPayload {
    pub component: String,
    pub document: String,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub values: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelCapability {
    pub file_out: bool,
    pub max_attachment_bytes: u64,
    pub accepted_types: Vec<String>,
}

impl ChannelCapability {
    pub fn accepts(&self, mime: &str) -> bool {
        if self.accepted_types.is_empty() {
            return true;
        }
        let mime = mime.trim().to_ascii_lowercase();
        self.accepted_types.iter().any(|pattern| {
            let pattern = pattern.trim().to_ascii_lowercase();
            if pattern == "*" || pattern == "*/*" {
                return true;
            }
            if let Some(prefix) = pattern.strip_suffix("/*") {
                return mime
                    .split('/')
                    .next()
                    .is_some_and(|kind| !prefix.is_empty() && kind == prefix);
            }
            pattern == mime
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocumentTarget {
    Test,
    Channel { capability: ChannelCapability },
    Adapter,
}

impl DocumentTarget {
    fn without_file_out(&self) -> bool {
        match self {
            DocumentTarget::Test => false,
            DocumentTarget::Channel { capability } => !capability.file_out,
            DocumentTarget::Adapter => true,
        }
    }
}

#[derive(Debug)]
pub struct DocumentJob {
    pub org: OrgId,
    pub effect_id: EffectId,
    pub effect_key: String,
    pub conversation_id: ConversationId,
    pub locale: PromptLocale,
    pub frozen: FlowRevisionDocument,
    pub message: Option<String>,
    pub values: BTreeMap<String, Value>,
    pub target: DocumentTarget,
    pub documents: DocumentsConfig,
}

struct PreparedDocument {
    sha256: String,
    blob_ref: String,
    size_bytes: u64,
}

pub fn assistant_locale(
    store: &Store,
    org: OrgId,
    agent: AgentId,
) -> Result<PromptLocale, StoreError> {
    match store.instructions().get(org, agent) {
        Ok(instructions) => Ok(PromptLocale::resolve_structured_json(
            &instructions.structured_json,
        )),
        Err(error) if error.is_not_found() => Ok(PromptLocale::default()),
        Err(error) => Err(error),
    }
}

pub async fn deliver(
    store: Arc<Store>,
    files: FileConfig,
    job: DocumentJob,
) -> Result<(), DeliveryFailure> {
    let link_required_before_fill = match &job.target {
        DocumentTarget::Test => false,
        DocumentTarget::Adapter => true,
        DocumentTarget::Channel { capability } => {
            !capability.file_out || !capability.accepts(DOCUMENT_MIME)
        }
    };
    if link_required_before_fill && job.documents.public_base().is_none() {
        return Err(DeliveryFailure::Permanent(missing_base_reason(&job.target)));
    }
    let fields: Vec<Value> = serde_json::from_str(&job.frozen.fields_json).map_err(|_| {
        DeliveryFailure::Permanent(
            "the frozen fields of the revision document are invalid".to_owned(),
        )
    })?;
    let values = format_document_values(&fields, &job.values, job.locale)
        .map_err(DeliveryFailure::Permanent)?;
    let request = serde_json::to_vec(&json!({
        "fields": fields,
        "values": Value::Object(values),
    }))
    .map_err(|_| {
        DeliveryFailure::Permanent("the document fill request could not be built".to_owned())
    })?;
    let org = job.org;
    let source = files
        .blob_folder
        .join(org.to_string())
        .join(&job.frozen.sha256);
    let fill_config = files.clone();
    let prepared = tokio::task::spawn_blocking(move || {
        fill_document_blob(&fill_config, org, &source, &request)
    })
    .await
    .map_err(|_| {
        DeliveryFailure::Transient("the document processor could not be joined".to_owned())
    })??;
    let attachment = NewChannelAttachment {
        name: job.frozen.name.clone(),
        mime: DOCUMENT_MIME.to_owned(),
        size_bytes: prepared.size_bytes,
        sha256: prepared.sha256.clone(),
        blob_path: prepared.blob_ref.clone(),
        extracted_text: None,
        extraction_status: "skipped",
        stored_at: None,
    };
    let external_id = format!("flow-effect:{}:{}", job.effect_id, job.effect_key);
    let link_required = match &job.target {
        DocumentTarget::Test => false,
        DocumentTarget::Adapter => true,
        DocumentTarget::Channel { capability } => {
            !capability.file_out
                || prepared.size_bytes > capability.max_attachment_bytes
                || !capability.accepts(DOCUMENT_MIME)
        }
    };
    if link_required {
        let Some(base) = job.documents.public_base() else {
            return Err(DeliveryFailure::Permanent(missing_base_reason(&job.target)));
        };
        let code = generate_code();
        let link = format!("{base}/d/{code}");
        let expires_at = store.now().saturating_add(job.documents.link_ttl_ms());
        let line = link_message(job.locale, &link, expires_at);
        let text = match job.message.as_deref() {
            Some(configured) if !configured.is_empty() => format!("{configured}\n{line}"),
            _ => line,
        };
        let outbox = matches!(&job.target, DocumentTarget::Channel { .. });
        let fresh = NewMessage {
            conversation_id: job.conversation_id,
            direction: Direction::Outbound,
            role: Role::Assistant,
            origin: Origin::Agent,
            author_name: None,
            text: text.clone(),
            attachments_json: "[]".to_owned(),
            external_id: Some(external_id),
            turn_id: None,
        };
        let output = outbox.then(|| NewOutboxItem {
            conversation_id: job.conversation_id,
            turn_id: TurnId::generate(),
            seq: 0,
            kind: "text".to_owned(),
            content_json: json!({ "text": text }).to_string(),
        });
        let code_hash = hash_code(&code);
        store
            .adapter_chat()
            .record_effect_link(org, fresh, attachment, &code_hash, expires_at, output)
            .map_err(|error| {
                DeliveryFailure::Transient(format!(
                    "could not record the document delivery: {error}"
                ))
            })?;
        return Ok(());
    }
    let fresh = NewMessage {
        conversation_id: job.conversation_id,
        direction: Direction::Outbound,
        role: Role::Assistant,
        origin: Origin::Agent,
        author_name: None,
        text: job.message.clone().unwrap_or_default(),
        attachments_json: "[]".to_owned(),
        external_id: Some(external_id),
        turn_id: None,
    };
    let output = match job.target {
        DocumentTarget::Test | DocumentTarget::Adapter => None,
        DocumentTarget::Channel { .. } => {
            let mut payload = json!({
                "blob_ref": prepared.blob_ref,
                "file_id": job.frozen.file_id.to_string(),
                "name": job.frozen.name,
                "mime": DOCUMENT_MIME,
                "size_bytes": prepared.size_bytes,
                "sha256": prepared.sha256,
            });
            if let Some(message) = job.message.as_ref() {
                payload["caption"] = Value::String(message.clone());
            }
            Some(NewOutboxItem {
                conversation_id: job.conversation_id,
                turn_id: TurnId::generate(),
                seq: 0,
                kind: "file".to_owned(),
                content_json: payload.to_string(),
            })
        }
    };
    store
        .messages()
        .record_effect_file(org, fresh, attachment, output)
        .map_err(|error| {
            DeliveryFailure::Transient(format!("could not record the document delivery: {error}"))
        })?;
    Ok(())
}

fn missing_base_reason(target: &DocumentTarget) -> String {
    if target.without_file_out() {
        NO_FILE_CHANNEL_REASON.to_owned()
    } else {
        NO_PUBLIC_BASE_REASON.to_owned()
    }
}

pub fn link_message(locale: PromptLocale, link: &str, expires_at: i64) -> String {
    let (month, day) = expiry_day_month(expires_at);
    match locale {
        PromptLocale::PtBr => format!(
            "Abra se\u{75} documento: {link} (dispon\u{ed}vel at\u{e9} {day:02}/{month:02})"
        ),
        PromptLocale::Es => {
            format!("Abra su documento: {link} (disponible hasta {day:02}/{month:02})")
        }
        PromptLocale::En => {
            format!("Open your document: {link} (available until {month:02}/{day:02})")
        }
    }
}

fn expiry_day_month(expires_at: i64) -> (u32, u32) {
    let days = expires_at.div_euclid(MILLIS_PER_DAY);
    let shifted = days + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    (month as u32, day as u32)
}

fn fill_document_blob(
    files: &FileConfig,
    org: OrgId,
    source: &Path,
    request: &[u8],
) -> Result<PreparedDocument, DeliveryFailure> {
    let metadata = fs::metadata(source).map_err(|_| {
        DeliveryFailure::Permanent("the original document content is not available".to_owned())
    })?;
    if !metadata.is_file() {
        return Err(DeliveryFailure::Permanent(
            "the original document content is not available".to_owned(),
        ));
    }
    let program = files.effective_extractor_path().map_err(|_| {
        DeliveryFailure::Permanent("the document processor is not available".to_owned())
    })?;
    if !program.is_file() {
        return Err(DeliveryFailure::Permanent(
            "the document processor is not available".to_owned(),
        ));
    }
    let folder = std::env::temp_dir().join(format!(
        "poph-document-fill-{}-{}",
        std::process::id(),
        uuid::Uuid::now_v7().simple()
    ));
    fs::create_dir_all(&folder).map_err(|_| {
        DeliveryFailure::Transient("could not prepare the document fill folder".to_owned())
    })?;
    let result = (|| {
        let request_path = folder.join("request.json");
        let output_path = folder.join("filled.pdf");
        fs::write(&request_path, request).map_err(|_| {
            DeliveryFailure::Transient("could not write the fill request".to_owned())
        })?;
        let args = vec![
            FILL_SUBCOMMAND.to_owned(),
            files.extraction_memory_bytes.to_string(),
            source.to_string_lossy().into_owned(),
            output_path.to_string_lossy().into_owned(),
            request_path.to_string_lossy().into_owned(),
        ];
        let response = run_extractor(files, &program, &args)?;
        let value: Value = serde_json::from_slice(&response).map_err(|_| {
            DeliveryFailure::Transient(
                "the document processor returned an invalid response".to_owned(),
            )
        })?;
        if value.get("ok").and_then(Value::as_bool) != Some(true) {
            let reason = value
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("damaged");
            return Err(document_failure(reason, &value));
        }
        let bytes = fs::read(&output_path).map_err(|_| {
            DeliveryFailure::Transient("the filled document was not produced".to_owned())
        })?;
        let written = poph_files::blob::write(&files.blob_folder, org, &bytes).map_err(|_| {
            DeliveryFailure::Transient("could not store the filled document".to_owned())
        })?;
        Ok(PreparedDocument {
            blob_ref: format!("{org}/{}", written.sha256),
            sha256: written.sha256,
            size_bytes: bytes.len() as u64,
        })
    })();
    let _ = fs::remove_dir_all(&folder);
    result
}

fn run_extractor(
    files: &FileConfig,
    program: &Path,
    args: &[String],
) -> Result<Vec<u8>, DeliveryFailure> {
    let mut child = Command::new(program)
        .args(args)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| {
            DeliveryFailure::Permanent("the document processor is not available".to_owned())
        })?;
    let deadline = Instant::now() + files.extraction_time;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(DeliveryFailure::Transient(
                        "the document processor took too long and was stopped".to_owned(),
                    ));
                }
                std::thread::sleep(EXTRACTOR_POLL);
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(DeliveryFailure::Transient(
                    "the document processor could not be supervised".to_owned(),
                ));
            }
        }
    };
    let mut output = Vec::new();
    if let Some(pipe) = child.stdout.take() {
        let mut limited = pipe.take(MAX_EXTRACTOR_OUTPUT + 1);
        let _ = limited.read_to_end(&mut output);
    }
    if !status.success() {
        return Err(DeliveryFailure::Transient(
            "the document processor stopped before finishing".to_owned(),
        ));
    }
    if output.len() as u64 > MAX_EXTRACTOR_OUTPUT {
        return Err(DeliveryFailure::Transient(
            "the document processor output exceeded the limit".to_owned(),
        ));
    }
    Ok(output)
}

fn document_failure(reason: &str, response: &Value) -> DeliveryFailure {
    if reason == "text_does_not_fit" {
        let fields: Vec<&str> = response
            .get("fields")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let detail = if fields.is_empty() {
            "text_does_not_fit: the text does not fit in the fields".to_owned()
        } else {
            format!(
                "text_does_not_fit: the text does not fit in the fields: {}",
                fields.join(", ")
            )
        };
        DeliveryFailure::Permanent(detail)
    } else {
        DeliveryFailure::Permanent(format!("the document could not be filled ({reason})"))
    }
}
