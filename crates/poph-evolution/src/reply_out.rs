use poph_types::{OutboundReply, ReplyKind};
use serde_json::{Map, Value};
use thiserror::Error;

use crate::error::EvolutionError;

pub const REPLY_LOCATION_LABEL: &str = "Location";
pub const REPLY_CONTACT_LABEL: &str = "Contact";
pub const REPLY_POLL_LABEL: &str = "Poll";
pub const REPLY_UNSUPPORTED_LABEL: &str = "Unsupported message";

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ReplyOutError {
    #[error("the quoted message has no external identifier")]
    MissingIdentifier,
    #[error("the quoted message has no chat address")]
    MissingAddress,
    #[error("the account number for the quoted message is not known yet")]
    OwnerPhoneUnavailable,
    #[error("the quoted message in a group has no known participant")]
    ParticipantUnavailable,
}

impl ReplyOutError {
    pub fn is_transient(&self) -> bool {
        matches!(self, ReplyOutError::OwnerPhoneUnavailable)
    }
}

impl From<ReplyOutError> for EvolutionError {
    fn from(error: ReplyOutError) -> Self {
        if error.is_transient() {
            EvolutionError::Network(error.to_string())
        } else {
            EvolutionError::InvalidConfiguration(error.to_string())
        }
    }
}

enum Field {
    Text(String),
    Uint(u32),
    True,
}

impl Field {
    fn json(&self) -> Value {
        match self {
            Field::Text(text) => Value::String(text.clone()),
            Field::Uint(value) => Value::from(*value),
            Field::True => Value::Bool(true),
        }
    }

    fn multipart(&self) -> String {
        match self {
            Field::Text(text) => text.clone(),
            Field::Uint(value) => value.to_string(),
            Field::True => "true".to_owned(),
        }
    }
}

enum Content {
    Text(String),
    Media {
        name: &'static str,
        fields: Vec<(&'static str, Field)>,
    },
}

struct Resolved {
    id: String,
    remote_jid: String,
    participant: String,
}

pub fn quoted_json(
    reply: &OutboundReply,
    destination: &str,
    owner_phone: Option<&str>,
) -> Result<Value, ReplyOutError> {
    let resolved = resolve(reply, destination, owner_phone)?;
    let message = message_json(&content(reply));
    let mut key = Map::new();
    key.insert("id".to_owned(), Value::String(resolved.id));
    key.insert(
        "participant".to_owned(),
        Value::String(resolved.participant),
    );
    key.insert("remoteJid".to_owned(), Value::String(resolved.remote_jid));
    let mut quoted = Map::new();
    quoted.insert("key".to_owned(), Value::Object(key));
    quoted.insert("message".to_owned(), message);
    Ok(Value::Object(quoted))
}

pub fn quoted_multipart_fields(
    reply: &OutboundReply,
    destination: &str,
    owner_phone: Option<&str>,
) -> Result<Vec<(String, String)>, ReplyOutError> {
    let resolved = resolve(reply, destination, owner_phone)?;
    let mut fields = vec![
        ("quoted[key][id]".to_owned(), resolved.id),
        ("quoted[key][remoteJid]".to_owned(), resolved.remote_jid),
        ("quoted[key][participant]".to_owned(), resolved.participant),
    ];
    match content(reply) {
        Content::Text(text) => fields.push(("quoted[message][conversation]".to_owned(), text)),
        Content::Media {
            name,
            fields: entries,
        } => {
            for (field, value) in entries {
                fields.push((
                    format!("quoted[message][{name}][{field}]"),
                    value.multipart(),
                ));
            }
        }
    }
    Ok(fields)
}

fn resolve(
    reply: &OutboundReply,
    destination: &str,
    owner_phone: Option<&str>,
) -> Result<Resolved, ReplyOutError> {
    let id = reply.external_id.trim();
    if id.is_empty() {
        return Err(ReplyOutError::MissingIdentifier);
    }
    let destination = destination.trim();
    let chat = non_empty(reply.chat_address.as_deref())
        .or_else(|| (!destination.is_empty()).then(|| destination.to_owned()))
        .ok_or(ReplyOutError::MissingAddress)?;
    let remote_jid = as_jid(&chat);
    let participant = if reply.from_account {
        let phone = non_empty(owner_phone).ok_or(ReplyOutError::OwnerPhoneUnavailable)?;
        as_jid(&phone)
    } else if let Some(author) = non_empty(reply.author_address.as_deref()) {
        as_jid(&author)
    } else if is_group(&chat) || is_group(destination) {
        return Err(ReplyOutError::ParticipantUnavailable);
    } else {
        remote_jid.clone()
    };
    Ok(Resolved {
        id: id.to_owned(),
        remote_jid,
        participant,
    })
}

fn content(reply: &OutboundReply) -> Content {
    let text = non_empty(reply.text.as_deref());
    let mime = non_empty(reply.mime.as_deref());
    let file_name = non_empty(reply.file_name.as_deref());
    let thumbnail = reply
        .thumbnail
        .as_ref()
        .map(|thumbnail| thumbnail.data.trim())
        .filter(|data| !data.is_empty())
        .map(str::to_owned);
    let seconds = seconds_from_ms(reply.duration_ms);
    match reply.kind {
        ReplyKind::Text => Content::Text(text.unwrap_or_default()),
        ReplyKind::Image => {
            let mut fields = Vec::new();
            push_text(&mut fields, "caption", text);
            push_text(&mut fields, "mimetype", mime);
            push_text(&mut fields, "jpegThumbnail", thumbnail);
            Content::Media {
                name: "imageMessage",
                fields,
            }
        }
        ReplyKind::Video => {
            let mut fields = Vec::new();
            push_text(&mut fields, "caption", text);
            push_seconds(&mut fields, seconds);
            push_text(&mut fields, "mimetype", mime);
            push_text(&mut fields, "jpegThumbnail", thumbnail);
            Content::Media {
                name: "videoMessage",
                fields,
            }
        }
        ReplyKind::Gif => {
            let mut fields = vec![("gifPlayback", Field::True)];
            push_text(&mut fields, "caption", text);
            push_seconds(&mut fields, seconds);
            push_text(&mut fields, "mimetype", mime);
            push_text(&mut fields, "jpegThumbnail", thumbnail);
            Content::Media {
                name: "videoMessage",
                fields,
            }
        }
        ReplyKind::Voice => {
            let mut fields = vec![("ptt", Field::True)];
            push_seconds(&mut fields, seconds);
            push_text(&mut fields, "mimetype", mime);
            Content::Media {
                name: "audioMessage",
                fields,
            }
        }
        ReplyKind::Audio => {
            let mut fields = Vec::new();
            push_seconds(&mut fields, seconds);
            push_text(&mut fields, "mimetype", mime);
            Content::Media {
                name: "audioMessage",
                fields,
            }
        }
        ReplyKind::Document => {
            let mut fields = Vec::new();
            push_text(&mut fields, "caption", text);
            push_text(&mut fields, "fileName", file_name);
            push_text(&mut fields, "mimetype", mime);
            push_text(&mut fields, "jpegThumbnail", thumbnail);
            Content::Media {
                name: "documentMessage",
                fields,
            }
        }
        ReplyKind::Sticker => {
            let mut fields = Vec::new();
            push_text(&mut fields, "mimetype", mime);
            push_text(&mut fields, "pngThumbnail", thumbnail);
            Content::Media {
                name: "stickerMessage",
                fields,
            }
        }
        ReplyKind::Location => {
            Content::Text(text.unwrap_or_else(|| REPLY_LOCATION_LABEL.to_owned()))
        }
        ReplyKind::Contact => Content::Text(text.unwrap_or_else(|| REPLY_CONTACT_LABEL.to_owned())),
        ReplyKind::Poll => Content::Text(text.unwrap_or_else(|| REPLY_POLL_LABEL.to_owned())),
        ReplyKind::Other => {
            Content::Text(text.unwrap_or_else(|| REPLY_UNSUPPORTED_LABEL.to_owned()))
        }
    }
}

fn push_text(fields: &mut Vec<(&'static str, Field)>, name: &'static str, value: Option<String>) {
    if let Some(value) = value {
        fields.push((name, Field::Text(value)));
    }
}

fn push_seconds(fields: &mut Vec<(&'static str, Field)>, seconds: Option<u32>) {
    if let Some(seconds) = seconds {
        fields.push(("seconds", Field::Uint(seconds)));
    }
}

fn message_json(content: &Content) -> Value {
    let mut message = Map::new();
    match content {
        Content::Text(text) => {
            message.insert("conversation".to_owned(), Value::String(text.clone()));
        }
        Content::Media { name, fields } => {
            let mut inner = Map::new();
            for (field, value) in fields {
                inner.insert((*field).to_owned(), value.json());
            }
            message.insert((*name).to_owned(), Value::Object(inner));
        }
    }
    Value::Object(message)
}

fn seconds_from_ms(duration_ms: Option<i64>) -> Option<u32> {
    let ms = duration_ms.filter(|value| *value > 0)?;
    let seconds = (ms as u64).div_ceil(1000);
    Some(u32::try_from(seconds).unwrap_or(u32::MAX))
}

fn non_empty(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn is_group(address: &str) -> bool {
    address.trim().to_ascii_lowercase().ends_with("@g.us")
}

fn as_jid(address: &str) -> String {
    let address = address.trim();
    if address.contains('@') {
        address.to_owned()
    } else {
        format!("{address}@s.whatsapp.net")
    }
}
