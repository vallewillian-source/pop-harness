use std::collections::BTreeMap;
use std::fmt;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::ids::{IntegrationId, OrgId};

pub const PROTOCOL_VERSION: u32 = 1;

pub const DEFAULT_ATTACHMENT_LIMIT: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    #[serde(rename = "name")]
    pub name: String,
    pub kind: String,
    #[serde(rename = "version")]
    pub version: String,
    #[serde(rename = "protocol")]
    pub protocol: u32,
    #[serde(default)]
    #[serde(rename = "capabilities")]
    pub capabilities: Capabilities,
    #[serde(default)]
    #[serde(rename = "limits")]
    pub limits: ChannelLimits,
    pub configuration: JsonSchema,
    #[serde(default)]
    pub secrets: JsonSchema,
}

impl Manifest {
    pub fn validate(&self) -> Result<(), IntegrationError> {
        if self.name.trim().is_empty() {
            return Err(IntegrationError::HandshakeRefused {
                reason: "the manifest does not carry the plugin name".to_owned(),
            });
        }
        if self.kind.trim().is_empty() {
            return Err(IntegrationError::HandshakeRefused {
                reason: "the manifest does not carry the integration kind (`kind`)".to_owned(),
            });
        }
        if self.configuration.0.is_null() {
            return Err(IntegrationError::HandshakeRefused {
                reason: "the manifest does not carry the configuration JSON Schema".to_owned(),
            });
        }
        self.configuration.validate("configuration")?;
        if !self.secrets.0.is_null() {
            self.secrets.validate("secrets")?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    #[serde(default)]
    pub text: bool,
    #[serde(default)]
    pub image_in: bool,
    #[serde(default)]
    pub file_in: bool,
    #[serde(default)]
    pub file_out: bool,
    #[serde(default)]
    pub typing: bool,
    #[serde(default)]
    pub read_receipt: bool,
    #[serde(default)]
    pub contacts: bool,
    #[serde(default)]
    pub start_conversation: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub reply: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_other_reply_kind(kind: &ReplyKind) -> bool {
    matches!(kind, ReplyKind::Other)
}

pub const REPLY_TEXT_MAX_CHARS: usize = 600;
pub const REPLY_THUMBNAIL_MAX_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplyKind {
    Text,
    Image,
    Video,
    Gif,
    Sticker,
    Voice,
    Audio,
    Document,
    Location,
    Contact,
    Poll,
    #[serde(other)]
    #[default]
    Other,
}

impl ReplyKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ReplyKind::Text => "text",
            ReplyKind::Image => "image",
            ReplyKind::Video => "video",
            ReplyKind::Gif => "gif",
            ReplyKind::Sticker => "sticker",
            ReplyKind::Voice => "voice",
            ReplyKind::Audio => "audio",
            ReplyKind::Document => "document",
            ReplyKind::Location => "location",
            ReplyKind::Contact => "contact",
            ReplyKind::Poll => "poll",
            ReplyKind::Other => "other",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "text" => ReplyKind::Text,
            "image" => ReplyKind::Image,
            "video" => ReplyKind::Video,
            "gif" => ReplyKind::Gif,
            "sticker" => ReplyKind::Sticker,
            "voice" => ReplyKind::Voice,
            "audio" => ReplyKind::Audio,
            "document" => ReplyKind::Document,
            "location" => ReplyKind::Location,
            "contact" => ReplyKind::Contact,
            "poll" => ReplyKind::Poll,
            _ => ReplyKind::Other,
        }
    }
}

pub const CONTACT_NAME_MAX_CHARS: usize = 200;
pub const CONTACT_ABOUT_MAX_CHARS: usize = 700;
pub const CONTACT_DESCRIPTION_MAX_CHARS: usize = 1000;
pub const CONTACT_MAX_WEBSITES: usize = 3;
pub const CONTACT_DETAILS_MAX_BYTES: usize = 8 * 1024;

pub fn clean_contact_text(text: &str, max_chars: usize) -> Option<String> {
    let cleaned: String = text
        .chars()
        .filter(|character| !character.is_control())
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(max_chars).collect())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AddressBookName {
    Keep,
    Clear,
    Set(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservationSource {
    AddressBookEvent,
    Snapshot,
    Message,
    Profile,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContactObservation {
    pub external_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    pub address_book_name: AddressBookName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub business_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
    pub source: ObservationSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_phone: Option<String>,
    pub observed_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelLimits {
    #[serde(default = "default_attachment_limit")]
    #[serde(rename = "max_attachment_bytes")]
    pub max_attachment_bytes: u64,
    #[serde(default)]
    #[serde(rename = "max_text_bytes")]
    pub max_text_bytes: u64,
    #[serde(default)]
    #[serde(rename = "accepted_types")]
    pub accepted_types: Vec<String>,
}

fn default_attachment_limit() -> u64 {
    DEFAULT_ATTACHMENT_LIMIT
}

impl Default for ChannelLimits {
    fn default() -> Self {
        Self {
            max_attachment_bytes: DEFAULT_ATTACHMENT_LIMIT,
            max_text_bytes: 0,
            accepted_types: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct JsonSchema(pub serde_json::Value);

impl JsonSchema {
    pub fn empty() -> Self {
        Self(serde_json::json!({"type": "object", "properties": {}}))
    }

    pub fn validate(&self, label: &'static str) -> Result<(), IntegrationError> {
        let mut reason = None;
        match self.0.as_object() {
            None => reason = Some("it is not a JSON object"),
            Some(object) => {
                if object.get("type").and_then(|t| t.as_str()) != Some("object") {
                    reason = Some("`type` is not \"object\"");
                } else if let Some(properties) = object.get("properties")
                    && !properties.is_object()
                {
                    reason = Some("`properties` is not an object");
                }
            }
        }
        match reason {
            None => Ok(()),
            Some(reason) => Err(IntegrationError::HandshakeRefused {
                reason: format!("the JSON Schema of {label} is invalid: {reason}"),
            }),
        }
    }
}

impl Default for JsonSchema {
    fn default() -> Self {
        Self::empty()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PluginsConfig {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde(rename = "integrations")]
    pub integrations: Vec<DeclaredPlugin>,
}

impl PluginsConfig {
    pub fn empty(&self) -> bool {
        self.integrations.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeclaredPlugin {
    pub kind: String,
    #[serde(rename = "program")]
    pub program: PathBuf,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde(rename = "arguments")]
    pub arguments: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InboundEvent {
    #[serde(rename = "integration")]
    pub integration: IntegrationId,
    pub external_id: String,
    pub peer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender: Option<String>,
    #[serde(default)]
    #[serde(rename = "text")]
    pub text: String,
    #[serde(default)]
    #[serde(rename = "attachments")]
    pub attachments: Vec<InboundAttachment>,
    #[serde(rename = "occurred_at")]
    pub occurred_at: i64,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    #[serde(rename = "metadata")]
    pub metadata: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<InboundReply>,
}

impl InboundEvent {
    pub fn validate(&self) -> Result<(), IntegrationError> {
        if self.external_id.trim().is_empty() {
            return Err(IntegrationError::Protocol {
                reason: "inbound event without `external_id`".to_owned(),
            });
        }
        if self.peer.trim().is_empty() {
            return Err(IntegrationError::Protocol {
                reason: "inbound event without `peer`".to_owned(),
            });
        }
        if self.occurred_at <= 0 {
            return Err(IntegrationError::Protocol {
                reason: "inbound event without a valid `occurred_at`".to_owned(),
            });
        }
        for attachment in &self.attachments {
            attachment.validate()?;
        }
        if let Some(reply) = &self.reply {
            reply.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InboundAttachment {
    Blob {
        #[serde(rename = "name")]
        name: String,
        mime: String,
        sha256: String,
        #[serde(rename = "size_bytes")]
        size_bytes: u64,
    },
    Bytes {
        #[serde(rename = "name")]
        name: String,
        mime: String,
        #[serde(rename = "data_base64")]
        data_base64: String,
    },
}

impl InboundAttachment {
    fn validate(&self) -> Result<(), IntegrationError> {
        let (name, mime) = match self {
            InboundAttachment::Blob {
                name,
                mime,
                sha256,
                size_bytes,
            } => {
                if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(IntegrationError::Protocol {
                        reason: format!(
                            "attachment `{name}` with an invalid sha256 (expected 64 hex digits)"
                        ),
                    });
                }
                if *size_bytes == 0 {
                    return Err(IntegrationError::Protocol {
                        reason: format!("attachment `{name}` with size zero"),
                    });
                }
                (name, mime)
            }
            InboundAttachment::Bytes {
                name,
                mime,
                data_base64,
            } => {
                if data_base64.is_empty() {
                    return Err(IntegrationError::Protocol {
                        reason: format!("attachment `{name}` without content"),
                    });
                }
                (name, mime)
            }
        };
        if name.trim().is_empty() || mime.trim().is_empty() {
            return Err(IntegrationError::Protocol {
                reason: "attachment without a name or without a MIME type".to_owned(),
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplyThumbnail {
    pub mime: String,
    pub data: String,
}

impl ReplyThumbnail {
    pub fn validate(&self) -> Result<(), IntegrationError> {
        if self.mime.trim().is_empty() {
            return Err(IntegrationError::Protocol {
                reason: "reply thumbnail without a MIME type".to_owned(),
            });
        }
        match decoded_base64_len(&self.data) {
            None => Err(IntegrationError::Protocol {
                reason: "reply thumbnail data is not valid base64".to_owned(),
            }),
            Some(bytes) if bytes > REPLY_THUMBNAIL_MAX_BYTES => Err(IntegrationError::Protocol {
                reason: format!(
                    "reply thumbnail has {bytes} decoded bytes; the limit is {REPLY_THUMBNAIL_MAX_BYTES}"
                ),
            }),
            Some(_) => Ok(()),
        }
    }
}

fn decoded_base64_len(data: &str) -> Option<usize> {
    if data.is_empty() || !data.len().is_multiple_of(4) {
        return None;
    }
    let padding = data.bytes().rev().take_while(|byte| *byte == b'=').count();
    if padding > 2 {
        return None;
    }
    let body = &data[..data.len() - padding];
    if !body
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/')
    {
        return None;
    }
    Some(data.len() / 4 * 3 - padding)
}

fn validate_reply_summary(
    text: &Option<String>,
    thumbnail: &Option<ReplyThumbnail>,
) -> Result<(), IntegrationError> {
    if let Some(text) = text {
        let characters = text.chars().count();
        if characters > REPLY_TEXT_MAX_CHARS {
            return Err(IntegrationError::Protocol {
                reason: format!(
                    "reply text has {characters} characters; the limit is {REPLY_TEXT_MAX_CHARS}"
                ),
            });
        }
    }
    if let Some(thumbnail) = thumbnail {
        thumbnail.validate()?;
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboundReply {
    pub external_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub from_account: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_address: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_name: Option<String>,
    #[serde(default, skip_serializing_if = "is_other_reply_kind")]
    pub kind: ReplyKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<ReplyThumbnail>,
}

impl InboundReply {
    pub fn validate(&self) -> Result<(), IntegrationError> {
        if self.external_id.trim().is_empty() {
            return Err(IntegrationError::Protocol {
                reason: "reply without `external_id`".to_owned(),
            });
        }
        if self
            .peer
            .as_deref()
            .is_some_and(|peer| peer.trim().is_empty())
        {
            return Err(IntegrationError::Protocol {
                reason: "reply with an empty `peer`".to_owned(),
            });
        }
        if self
            .author_address
            .as_deref()
            .is_some_and(|address| address.trim().is_empty())
        {
            return Err(IntegrationError::Protocol {
                reason: "reply with an empty `author_address`".to_owned(),
            });
        }
        validate_reply_summary(&self.text, &self.thumbnail)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboundReply {
    pub external_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_address: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub from_account: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_address: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_name: Option<String>,
    #[serde(default, skip_serializing_if = "is_other_reply_kind")]
    pub kind: ReplyKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<ReplyThumbnail>,
}

impl OutboundReply {
    pub fn validate(&self) -> Result<(), IntegrationError> {
        if self.external_id.trim().is_empty() {
            return Err(IntegrationError::Protocol {
                reason: "reply without `external_id`".to_owned(),
            });
        }
        if self
            .chat_address
            .as_deref()
            .is_some_and(|address| address.trim().is_empty())
        {
            return Err(IntegrationError::Protocol {
                reason: "reply with an empty `chat_address`".to_owned(),
            });
        }
        if self
            .author_address
            .as_deref()
            .is_some_and(|address| address.trim().is_empty())
        {
            return Err(IntegrationError::Protocol {
                reason: "reply with an empty `author_address`".to_owned(),
            });
        }
        validate_reply_summary(&self.text, &self.thumbnail)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OutboundCommand {
    #[serde(rename = "send_text")]
    Text(SendText),
    #[serde(rename = "send_file")]
    File(SendFile),
    #[serde(rename = "set_presence")]
    Presence(SetPresence),
}

impl OutboundCommand {
    pub fn protocol_name(&self) -> &'static str {
        match self {
            OutboundCommand::Text(_) => "send_text",
            OutboundCommand::File(_) => "send_file",
            OutboundCommand::Presence(_) => "set_presence",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendText {
    #[serde(rename = "idempotency")]
    pub idempotency: String,
    pub peer: String,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<OutboundReply>,
}

impl SendText {
    pub fn validate(&self) -> Result<(), IntegrationError> {
        if let Some(reply) = &self.reply {
            reply.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendFile {
    #[serde(rename = "idempotency")]
    pub idempotency: String,
    pub peer: String,
    #[serde(rename = "name")]
    pub name: String,
    pub mime: String,
    #[serde(rename = "size_bytes")]
    pub size_bytes: u64,
    pub sha256: String,
    pub blob_ref: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(rename = "caption")]
    pub caption: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<OutboundReply>,
}

impl SendFile {
    pub fn validate(&self) -> Result<(), IntegrationError> {
        if let Some(reply) = &self.reply {
            reply.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Presence {
    #[serde(rename = "typing")]
    Typing,
    #[serde(rename = "paused")]
    Paused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetPresence {
    pub peer: String,
    #[serde(rename = "state")]
    pub state: Presence,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum StateEvent {
    #[serde(rename = "connected")]
    Connected {
        #[serde(default)]
        #[serde(rename = "since")]
        since: i64,
    },
    #[serde(rename = "disconnected")]
    Disconnected {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[serde(rename = "reason")]
        reason: Option<String>,
    },
    Qr {
        #[serde(rename = "code")]
        code: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[serde(rename = "expires_at")]
        expires_at: Option<i64>,
    },
    #[serde(rename = "error")]
    Error {
        #[serde(rename = "code")]
        code: String,
        #[serde(rename = "message")]
        message: String,
        #[serde(default)]
        #[serde(rename = "transient")]
        transient: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(rename = "detail")]
    pub detail: Option<String>,
}

impl Health {
    pub fn ok(detail: impl Into<String>) -> Self {
        Self {
            ok: true,
            detail: Some(detail.into()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandError {
    #[serde(rename = "code")]
    pub code: String,
    #[serde(rename = "message")]
    pub message: String,
    #[serde(default)]
    #[serde(rename = "transient")]
    pub transient: bool,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Handshake {
    #[serde(rename = "protocol")]
    pub protocol: u32,
    #[serde(rename = "integration")]
    pub integration: IntegrationId,
    pub org: OrgId,
    pub kind: String,
    #[serde(default)]
    pub config: serde_json::Value,
    #[serde(default)]
    pub secrets: BTreeMap<String, String>,
}

impl fmt::Debug for Handshake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Handshake")
            .field("protocol", &self.protocol)
            .field("integration", &self.integration)
            .field("org", &self.org)
            .field("kind", &self.kind)
            .field("config", &self.config)
            .field(
                "secrets",
                &format_args!("{} key(s) [hidden]", self.secrets.len()),
            )
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HostMessage {
    Handshake(Handshake),
    #[serde(rename = "command")]
    Command {
        id: u64,
        #[serde(rename = "command")]
        command: OutboundCommand,
    },
    #[serde(rename = "health")]
    Health {
        id: u64,
    },
    #[serde(rename = "shutdown")]
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PluginMessage {
    HandshakeOk {
        protocol: u32,
        #[serde(rename = "manifest")]
        manifest: Manifest,
    },
    Event {
        event: InboundEvent,
    },
    #[serde(rename = "state")]
    State {
        state: StateEvent,
    },
    #[serde(rename = "result")]
    Result {
        id: u64,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[serde(rename = "error")]
        error: Option<CommandError>,
    },
    #[serde(rename = "health")]
    Health {
        id: u64,
        #[serde(rename = "health")]
        health: Health,
    },
    #[serde(rename = "error")]
    Error {
        #[serde(rename = "code")]
        code: String,
        #[serde(rename = "message")]
        message: String,
        #[serde(default)]
        #[serde(rename = "transient")]
        transient: bool,
    },
}

pub type CommandFuture =
    Pin<Box<dyn Future<Output = Result<(), IntegrationError>> + Send + 'static>>;

pub type HealthFuture =
    Pin<Box<dyn Future<Output = Result<Health, IntegrationError>> + Send + 'static>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IntegrationState {
    Starting,
    Ready,
    Restarting { failures: u32, wait_ms: u64 },
    Down { failures: u32, reason: String },
    Closed,
}

impl IntegrationState {
    pub fn is_ready(&self) -> bool {
        matches!(self, IntegrationState::Ready)
    }

    pub fn is_closed(&self) -> bool {
        matches!(
            self,
            IntegrationState::Down { .. } | IntegrationState::Closed
        )
    }
}

pub trait EventSink: Send + Sync + 'static {
    fn receive(&self, event: IntegrationEvent);
}

#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum IntegrationEvent {
    Inbound(InboundEvent),
    State(StateEvent),
}

pub trait Integration: Send + Sync + 'static {
    fn manifest(&self) -> Option<Manifest>;

    fn state(&self) -> IntegrationState;

    fn send_text(&self, command: SendText) -> CommandFuture;

    fn send_file(&self, command: SendFile) -> CommandFuture;

    fn set_presence(&self, command: SetPresence) -> CommandFuture;

    fn health(&self) -> HealthFuture;
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum IntegrationError {
    #[error("could not start the plugin `{program}`: {reason}")]
    StartFailed { program: String, reason: String },

    #[error("incompatible protocol: the host speaks {expected} and the plugin spoke {received}")]
    IncompatibleProtocol { expected: u32, received: u32 },

    #[error("handshake refused: {reason}")]
    HandshakeRefused { reason: String },

    #[error("invalid plugin protocol: {reason}")]
    Protocol { reason: String },

    #[error("message of {bytes} bytes goes past the limit of {cap} bytes")]
    MessageTooLarge { bytes: usize, cap: usize },

    #[error("integration unavailable: {reason}")]
    Unavailable { reason: String },

    #[error("timed out in {operation} after {limit_ms} ms")]
    Timeout { operation: String, limit_ms: u64 },

    #[error("the plugin refused {operation}: {code} ({message})")]
    Refused {
        operation: String,
        code: String,
        message: String,
        transient: bool,
    },

    #[error("integration down after {failures} failures in a row: {reason}")]
    Down { failures: u32, reason: String },

    #[error("integration closed")]
    Closed,
}

impl IntegrationError {
    pub fn is_transient(&self) -> bool {
        match self {
            IntegrationError::Unavailable { .. } | IntegrationError::Timeout { .. } => true,
            IntegrationError::Refused { transient, .. } => *transient,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_manifest() -> Manifest {
        Manifest {
            name: "Eco".to_owned(),
            kind: "eco".to_owned(),
            version: "1.0.0".to_owned(),
            protocol: PROTOCOL_VERSION,
            capabilities: Capabilities {
                text: true,
                file_out: true,
                ..Capabilities::default()
            },
            limits: ChannelLimits::default(),
            configuration: JsonSchema(serde_json::json!({
                "type": "object",
                "properties": {"modo": {"type": "string"}}
            })),
            secrets: JsonSchema(serde_json::json!({
                "type": "object",
                "properties": {"token": {"type": "string"}}
            })),
        }
    }

    #[test]
    fn valid_manifest_passes() {
        assert_eq!(sample_manifest().validate(), Ok(()));
    }

    #[test]
    fn manifest_without_kind_is_rejected() {
        let mut manifest = sample_manifest();
        manifest.kind = "  ".to_owned();
        assert!(matches!(
            manifest.validate(),
            Err(IntegrationError::HandshakeRefused { .. })
        ));
    }

    #[test]
    fn schema_that_is_not_object_is_rejected() {
        let mut manifest = sample_manifest();
        manifest.configuration = JsonSchema(serde_json::json!({"type": "array"}));
        let error = manifest.validate().unwrap_err();
        assert!(error.to_string().contains("configuration"), "{error}");
    }

    #[test]
    fn handshake_hides_secrets_in_debug() {
        let secret = "super-secret-tok-123".to_owned();
        let handshake = Handshake {
            protocol: PROTOCOL_VERSION,
            integration: IntegrationId::generate(),
            org: OrgId::generate(),
            kind: "eco".to_owned(),
            config: serde_json::json!({"modo": "normal"}),
            secrets: BTreeMap::from([("token".to_owned(), secret.clone())]),
        };
        let text = format!("{handshake:?} {handshake:#?}");
        assert!(!text.contains(&secret), "debug leaked: {text}");
        assert!(text.contains("1 key(s) [hidden]"), "{text}");

        let json = serde_json::to_string(&handshake).unwrap();
        assert!(json.contains(&secret));
    }

    #[test]
    fn valid_event_passes_and_missing_external_id_fails() {
        let event = InboundEvent {
            integration: IntegrationId::generate(),
            external_id: "abc-1".to_owned(),
            peer: "5511999999999".to_owned(),
            sender: None,
            text: "hi".to_owned(),
            attachments: vec![InboundAttachment::Blob {
                name: "manual.pdf".to_owned(),
                mime: "application/pdf".to_owned(),
                sha256: "a".repeat(64),
                size_bytes: 10,
            }],
            occurred_at: 1_795_140_000_000,
            metadata: serde_json::Value::Null,
            reply: None,
        };
        assert_eq!(event.validate(), Ok(()));

        let mut without_id = event.clone();
        without_id.external_id = String::new();
        assert!(matches!(
            without_id.validate(),
            Err(IntegrationError::Protocol { .. })
        ));

        let mut short_sha = event;
        short_sha.attachments = vec![InboundAttachment::Blob {
            name: "manual.pdf".to_owned(),
            mime: "application/pdf".to_owned(),
            sha256: "abc".to_owned(),
            size_bytes: 10,
        }];
        assert!(short_sha.validate().is_err());
    }

    #[test]
    fn protocol_messages_have_documented_shape() {
        let command = HostMessage::Command {
            id: 7,
            command: OutboundCommand::Text(SendText {
                idempotency: "turno:0".to_owned(),
                peer: "5511".to_owned(),
                text: "hi".to_owned(),
                reply: None,
            }),
        };
        let json = serde_json::to_value(&command).unwrap();
        assert_eq!(json["type"], "command");
        assert_eq!(json["id"], 7);
        assert_eq!(json["command"]["kind"], "send_text");
        assert_eq!(json["command"]["text"], "hi");

        let response: PluginMessage = serde_json::from_str(
            r#"{"type":"result","id":7,"ok":false,"error":{"code":"401","message":"session dropped","transient":false}}"#,
        )
        .unwrap();
        assert!(matches!(response, PluginMessage::Result { ok: false, .. }));

        let future: PluginMessage =
            serde_json::from_str(r#"{"type":"result","id":1,"ok":true,"extra":42}"#).unwrap();
        assert!(matches!(future, PluginMessage::Result { ok: true, .. }));
    }

    #[test]
    fn transient_error_is_recognised() {
        assert!(
            IntegrationError::Timeout {
                operation: "command".to_owned(),
                limit_ms: 10
            }
            .is_transient()
        );
        assert!(
            !IntegrationError::IncompatibleProtocol {
                expected: 1,
                received: 2
            }
            .is_transient()
        );
        assert!(
            IntegrationError::Refused {
                operation: "send_text".to_owned(),
                code: "429".to_owned(),
                message: "slow down".to_owned(),
                transient: true,
            }
            .is_transient()
        );
    }

    fn sample_inbound_reply() -> InboundReply {
        InboundReply {
            external_id: "wamid.1".to_owned(),
            peer: Some("5511888888888".to_owned()),
            from_account: true,
            author_address: Some("5511777777777".to_owned()),
            author_name: Some("Ana".to_owned()),
            kind: ReplyKind::Image,
            text: Some("this one".to_owned()),
            duration_ms: Some(1234),
            file_name: Some("photo.jpg".to_owned()),
            mime: Some("image/jpeg".to_owned()),
            thumbnail: Some(ReplyThumbnail {
                mime: "image/jpeg".to_owned(),
                data: "/9j/4AAQ".to_owned(),
            }),
        }
    }

    fn sample_outbound_reply() -> OutboundReply {
        OutboundReply {
            external_id: "wamid.2".to_owned(),
            chat_address: Some("5511999999999".to_owned()),
            from_account: false,
            author_address: Some("5511666666666".to_owned()),
            author_name: Some("Ben".to_owned()),
            kind: ReplyKind::Text,
            text: Some("the quoted text".to_owned()),
            duration_ms: None,
            file_name: None,
            mime: None,
            thumbnail: None,
        }
    }

    fn sample_event() -> InboundEvent {
        InboundEvent {
            integration: IntegrationId::generate(),
            external_id: "abc-1".to_owned(),
            peer: "5511999999999".to_owned(),
            sender: None,
            text: "hi".to_owned(),
            attachments: Vec::new(),
            occurred_at: 1_795_140_000_000,
            metadata: serde_json::Value::Null,
            reply: None,
        }
    }

    #[test]
    fn protocol_version_stays_one() {
        assert_eq!(PROTOCOL_VERSION, 1);
    }

    #[test]
    fn capabilities_reply_defaults_to_false_and_is_omitted_when_false() {
        assert!(!Capabilities::default().reply);
        let value = serde_json::to_value(Capabilities::default()).unwrap();
        assert!(value.get("reply").is_none(), "{value}");

        let capable = Capabilities {
            reply: true,
            ..Capabilities::default()
        };
        let value = serde_json::to_value(capable).unwrap();
        assert_eq!(value["reply"], true);

        let old: Capabilities = serde_json::from_str(r#"{"text":true}"#).unwrap();
        assert!(old.text);
        assert!(!old.reply);
    }

    #[test]
    fn old_payloads_without_reply_deserialize_and_stay_without_reply() {
        let old_event = serde_json::json!({
            "integration": sample_event().integration,
            "external_id": "abc-1",
            "peer": "5511999999999",
            "text": "hi",
            "attachments": [],
            "occurred_at": 1795140000000_i64,
            "metadata": null,
        });
        let event: InboundEvent = serde_json::from_value(old_event).unwrap();
        assert_eq!(event.reply, None);
        let value = serde_json::to_value(&event).unwrap();
        assert!(value.get("reply").is_none(), "{value}");

        let text: SendText =
            serde_json::from_str(r#"{"idempotency":"t:0","peer":"5511","text":"hi"}"#).unwrap();
        assert_eq!(text.reply, None);
        let value = serde_json::to_value(&text).unwrap();
        assert!(value.get("reply").is_none(), "{value}");

        let file: SendFile = serde_json::from_str(
            r#"{"idempotency":"t:1","peer":"5511","name":"a.pdf","mime":"application/pdf","size_bytes":10,"sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","blob_ref":"org/abc"}"#,
        )
        .unwrap();
        assert_eq!(file.reply, None);
        let value = serde_json::to_value(&file).unwrap();
        assert!(value.get("reply").is_none(), "{value}");
    }

    #[test]
    fn inbound_reply_round_trips_and_omits_empty_fields() {
        let reply = sample_inbound_reply();
        assert_eq!(reply.validate(), Ok(()));
        let value = serde_json::to_value(&reply).unwrap();
        assert_eq!(value["external_id"], "wamid.1");
        assert_eq!(value["peer"], "5511888888888");
        assert_eq!(value["from_account"], true);
        assert_eq!(value["author_address"], "5511777777777");
        assert_eq!(value["author_name"], "Ana");
        assert_eq!(value["kind"], "image");
        assert_eq!(value["text"], "this one");
        assert_eq!(value["duration_ms"], 1234);
        assert_eq!(value["file_name"], "photo.jpg");
        assert_eq!(value["mime"], "image/jpeg");
        assert_eq!(value["thumbnail"]["mime"], "image/jpeg");
        assert_eq!(value["thumbnail"]["data"], "/9j/4AAQ");
        let decoded: InboundReply = serde_json::from_value(value).unwrap();
        assert_eq!(decoded, reply);

        let minimal = InboundReply {
            external_id: "wamid.9".to_owned(),
            peer: None,
            from_account: false,
            author_address: None,
            author_name: None,
            kind: ReplyKind::Other,
            text: None,
            duration_ms: None,
            file_name: None,
            mime: None,
            thumbnail: None,
        };
        let value = serde_json::to_value(&minimal).unwrap();
        assert_eq!(
            value.as_object().unwrap().len(),
            1,
            "only external_id is written: {value}"
        );
        let decoded: InboundReply = serde_json::from_value(value).unwrap();
        assert_eq!(decoded, minimal);
    }

    #[test]
    fn unknown_reply_kind_deserializes_as_other() {
        let reply: InboundReply =
            serde_json::from_str(r#"{"external_id":"x","kind":"hologram"}"#).unwrap();
        assert_eq!(reply.kind, ReplyKind::Other);
        assert_eq!(ReplyKind::parse("hologram"), ReplyKind::Other);
        assert_eq!(ReplyKind::parse(""), ReplyKind::Other);
        for kind in [
            ReplyKind::Text,
            ReplyKind::Image,
            ReplyKind::Video,
            ReplyKind::Gif,
            ReplyKind::Sticker,
            ReplyKind::Voice,
            ReplyKind::Audio,
            ReplyKind::Document,
            ReplyKind::Location,
            ReplyKind::Contact,
            ReplyKind::Poll,
            ReplyKind::Other,
        ] {
            assert_eq!(ReplyKind::parse(kind.as_str()), kind, "{kind:?}");
            let text = serde_json::to_string(&kind).unwrap();
            let parsed: ReplyKind = serde_json::from_str(&text).unwrap();
            assert_eq!(parsed, kind, "{kind:?}");
        }
    }

    #[test]
    fn outbound_reply_round_trips_in_send_text_and_send_file() {
        let reply = sample_outbound_reply();
        assert_eq!(reply.validate(), Ok(()));

        let text = SendText {
            idempotency: "t:0".to_owned(),
            peer: "5511999999999".to_owned(),
            text: "answer".to_owned(),
            reply: Some(reply.clone()),
        };
        assert_eq!(text.validate(), Ok(()));
        let value = serde_json::to_value(&text).unwrap();
        assert_eq!(value["reply"]["external_id"], "wamid.2");
        assert_eq!(value["reply"]["chat_address"], "5511999999999");
        assert_eq!(value["reply"]["kind"], "text");
        assert!(value["reply"].get("from_account").is_none(), "{value}");
        let decoded: SendText = serde_json::from_value(value).unwrap();
        assert_eq!(decoded, text);

        let file = SendFile {
            idempotency: "t:1".to_owned(),
            peer: "5511999999999".to_owned(),
            name: "manual.pdf".to_owned(),
            mime: "application/pdf".to_owned(),
            size_bytes: 10,
            sha256: "a".repeat(64),
            blob_ref: "org/abc".to_owned(),
            caption: None,
            reply: Some(reply),
        };
        assert_eq!(file.validate(), Ok(()));
        let value = serde_json::to_value(&file).unwrap();
        assert_eq!(value["reply"]["external_id"], "wamid.2");
        let decoded: SendFile = serde_json::from_value(value).unwrap();
        assert_eq!(decoded, file);
    }

    #[test]
    fn reply_limits_are_enforced() {
        assert_eq!(REPLY_TEXT_MAX_CHARS, 600);
        assert_eq!(REPLY_THUMBNAIL_MAX_BYTES, 16 * 1024);

        let mut reply = sample_inbound_reply();
        reply.text = Some("\u{00e9}".repeat(REPLY_TEXT_MAX_CHARS));
        assert_eq!(reply.validate(), Ok(()));
        reply.text = Some("\u{00e9}".repeat(REPLY_TEXT_MAX_CHARS + 1));
        let error = reply.validate().unwrap_err();
        assert!(
            error.to_string().contains("600"),
            "text limit must be named: {error}"
        );

        let mut event = sample_event();
        event.reply = Some(reply);
        assert!(event.validate().is_err());

        let exact = format!("{}==", "A".repeat(21846));
        let thumbnail = ReplyThumbnail {
            mime: "image/jpeg".to_owned(),
            data: exact,
        };
        assert_eq!(thumbnail.validate(), Ok(()));

        let oversized = format!("{}=", "A".repeat(21847));
        let thumbnail = ReplyThumbnail {
            mime: "image/jpeg".to_owned(),
            data: oversized,
        };
        let error = thumbnail.validate().unwrap_err();
        assert!(
            error.to_string().contains("16384"),
            "thumbnail limit must be named: {error}"
        );

        let invalid = ReplyThumbnail {
            mime: "image/jpeg".to_owned(),
            data: "not*base64".to_owned(),
        };
        assert!(invalid.validate().is_err());

        let without_mime = ReplyThumbnail {
            mime: String::new(),
            data: "/9j/4AAQ".to_owned(),
        };
        assert!(without_mime.validate().is_err());

        let mut outbound = sample_outbound_reply();
        outbound.text = Some("a".repeat(REPLY_TEXT_MAX_CHARS + 1));
        let command = SendText {
            idempotency: "t:0".to_owned(),
            peer: "5511".to_owned(),
            text: "answer".to_owned(),
            reply: Some(outbound),
        };
        assert!(command.validate().is_err());
    }
}
