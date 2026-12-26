use base64::Engine as _;
use poph_types::{
    InboundAttachment, InboundEvent, IntegrationId, Secret, StateEvent, UnsupportedContent,
};
use serde_json::Value;
use thiserror::Error;

pub const MESSAGE_EVENT: &str = "messages.upsert";

pub const SECRET_HEADER: &str = "X-Evolution-Webhook-Secret";

pub const ATTACHMENT_DAYS: i64 = 4;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum WebhookError {
    #[error("webhook refused: the integration has no secret configured")]
    NoSecretConfigured,
    #[error("webhook refused: missing the `{SECRET_HEADER}` header")]
    SecretMissing,
    #[error("webhook refused: invalid secret")]
    SecretMismatch,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Policy {
    pub accept_from_me: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReactorKind {
    Account,
    Contact,
    Participant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimestampPrecision {
    Milliseconds,
    Seconds,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionEvent {
    pub integration: IntegrationId,
    pub envelope_id: String,
    pub target_id: String,
    pub target_from_me: bool,
    pub emoji: String,
    pub reactor_kind: ReactorKind,
    pub reactor_phone: Option<String>,
    pub reactor_lid: Option<String>,
    pub chat: String,
    pub chat_alias: Option<String>,
    pub participant: Option<String>,
    pub push_name: Option<String>,
    pub ts_ms: i64,
    pub precision: TimestampPrecision,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionRecord {
    pub envelope_id: String,
    pub target_id: String,
    pub target_from_me: bool,
    pub emoji: String,
    pub reactor_kind: ReactorKind,
    pub reactor_phone: Option<String>,
    pub reactor_lid: Option<String>,
    pub chat: String,
    pub chat_alias: Option<String>,
    pub participant: Option<String>,
    pub push_name: Option<String>,
    pub ts_ms: i64,
    pub precision: TimestampPrecision,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AttachmentToDownload {
    pub name: String,
    pub mime: String,
    pub message_id: String,
    pub declared_size: Option<u64>,
    pub data: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Image,
    Audio,
    Video,
    Sticker,
    Document,
}

impl MediaKind {
    pub fn label(self) -> &'static str {
        match self {
            MediaKind::Image => "image",
            MediaKind::Audio => "audio",
            MediaKind::Video => "video",
            MediaKind::Sticker => "sticker",
            MediaKind::Document => "document",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceivedMedia {
    pub kind: MediaKind,
    pub mime: String,
    pub caption: Option<String>,
    pub name: Option<String>,
    pub declared_size: Option<u64>,
    pub duration_ms: Option<u64>,
    pub voice: bool,
    pub forwarded: bool,
    pub gif: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReceivedEntry {
    pub event: InboundEvent,
    pub attachments: Vec<AttachmentToDownload>,
    pub media: Option<ReceivedMedia>,
}

impl ReceivedEntry {
    pub fn with_attachments(mut self, attachments: Vec<InboundAttachment>) -> InboundEvent {
        self.event.attachments = attachments;
        self.event
    }
}

#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum Decision {
    Inbound(ReceivedEntry),
    Reaction(ReactionEvent),
    State(StateEvent),
    Ignored(IgnoreReason),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IgnoreReason {
    UnknownEvent(String),
    MissingId,
    MissingSender,
    FromMe,
    NoContent,
    AttachmentNotSupported(String),
    MimeNotSupported(String),
    MissingTimestamp,
    NewsletterSender,
    StatusBroadcast,
    MalformedReaction,
    ChatMismatch,
}

pub fn check_secret(expected: &Secret, received: Option<&str>) -> Result<(), WebhookError> {
    if expected.expose().trim().is_empty() {
        return Err(WebhookError::NoSecretConfigured);
    }
    let Some(received) = received else {
        return Err(WebhookError::SecretMissing);
    };
    if constant_time_equal(expected.expose().as_bytes(), received.trim().as_bytes()) {
        Ok(())
    } else {
        Err(WebhookError::SecretMismatch)
    }
}

fn constant_time_equal(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut difference = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        difference |= x ^ y;
    }
    difference == 0
}

pub fn interpret(integration: IntegrationId, body: &Value, policy: &Policy) -> Decision {
    interpret_mode(integration, body, policy, false)
}

pub fn interpret_media(integration: IntegrationId, body: &Value, policy: &Policy) -> Decision {
    interpret_mode(integration, body, policy, true)
}

fn interpret_mode(
    integration: IntegrationId,
    body: &Value,
    policy: &Policy,
    decode_all_media: bool,
) -> Decision {
    let event = body
        .get("event")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned();

    if is_state_event(&event) {
        return Decision::State(channel_state(body, &event));
    }
    if !event.eq_ignore_ascii_case(MESSAGE_EVENT) {
        return Decision::Ignored(IgnoreReason::UnknownEvent(event));
    }

    let data = body.get("data").cloned().unwrap_or(Value::Null);
    let key = data.get("key").cloned().unwrap_or(Value::Null);

    let Some(id) = text_in(&key, "id") else {
        return Decision::Ignored(IgnoreReason::MissingId);
    };
    let Some(jid) = text_in(&key, "remoteJid") else {
        return Decision::Ignored(IgnoreReason::MissingSender);
    };
    if jid == "status@broadcast" {
        return Decision::Ignored(IgnoreReason::StatusBroadcast);
    }
    if jid.ends_with("@newsletter") {
        return Decision::Ignored(IgnoreReason::NewsletterSender);
    }

    let raw_message = data.get("message").cloned().unwrap_or(Value::Null);
    let content = if decode_all_media {
        unwrap_media_message(raw_message)
    } else {
        unwrap_message(raw_message)
    };
    if let Some(reaction) = content.get("reactionMessage") {
        return match reaction_details(&data, &key, reaction) {
            Ok(details) => Decision::Reaction(details.into_event(integration)),
            Err(reason) => Decision::Ignored(reason),
        };
    }

    let from_me = key.get("fromMe").and_then(Value::as_bool).unwrap_or(false);
    if from_me && !policy.accept_from_me {
        return Decision::Ignored(IgnoreReason::FromMe);
    }
    let Some(ocorrido_em) = timestamp_ms(&data) else {
        return Decision::Ignored(IgnoreReason::MissingTimestamp);
    };

    let Some((peer, chat_alias, group)) = chat_peer(&key) else {
        return Decision::Ignored(IgnoreReason::MissingSender);
    };
    let sender = if group {
        text_in(&key, "participant")
    } else {
        None
    };

    let mut text = extract_text(&content);
    let mut attachments: Vec<AttachmentToDownload> = Vec::new();
    let mut media: Option<ReceivedMedia> = None;

    if let Some((kind, value)) = media_content(&content)
        && (decode_all_media
            || matches!(kind, MediaKind::Image | MediaKind::Document)
            || is_gif_video(kind, value))
    {
        let descriptor = received_media(kind, value);
        let legacy_document_refused =
            !decode_all_media && kind == MediaKind::Document && !supported_mime(&descriptor.mime);
        if legacy_document_refused {
            let history = UnsupportedContent::File.history_text();
            text = Some(match text.take() {
                Some(caption) if !caption.trim().is_empty() => {
                    format!("{}\n{history}", caption.trim())
                }
                _ => history.to_owned(),
            });
            media = Some(descriptor);
        } else {
            if text.is_none() {
                text = descriptor.caption.clone();
            }
            if !decode_all_media && from_me && text.is_none() {
                text = Some(UnsupportedContent::File.history_text().to_owned());
            }
            attachments.push(AttachmentToDownload {
                name: attachment_name(kind, value, &id, &descriptor.mime),
                mime: descriptor.mime.clone(),
                message_id: id.clone(),
                declared_size: descriptor.declared_size,
                data: data.clone(),
            });
            media = Some(descriptor);
        }
    } else if let Some((kind, value)) = unsupported_attachment(&content) {
        if decode_all_media {
            text = Some(kind.history_text().to_owned());
        } else {
            let media_kind = unsupported_media_kind(kind);
            if let Some(media_kind) = media_kind {
                media = Some(legacy_unsupported_media(media_kind, value));
            }
            text = Some(kind.history_text().to_owned());
        }
    }

    if text.is_none() && attachments.is_empty() {
        return Decision::Ignored(IgnoreReason::NoContent);
    }

    let mut metadata = serde_json::json!({
        "canal": "whatsapp",
        "remote_jid": jid,
        "from_me": from_me,
        "grupo": group,
        "instance": body.get("instance").and_then(Value::as_str),
    });
    if let Some(alias) = chat_alias {
        metadata["chat_alias"] = Value::String(alias);
    }
    if !from_me
        && !group
        && let Some(name) = text_in(&data, "pushName")
    {
        metadata["push_name"] = Value::String(name.trim().to_owned());
    }

    let reply = crate::reply_in::parse_reply(&data);

    let event = InboundEvent {
        integration,
        external_id: id,
        peer: peer.clone(),
        sender,
        text: text.unwrap_or_default(),
        attachments: Vec::new(),
        occurred_at: ocorrido_em,
        metadata,
        reply,
    };

    Decision::Inbound(ReceivedEntry {
        event,
        attachments,
        media,
    })
}

fn media_content(content: &Value) -> Option<(MediaKind, &Value)> {
    const KEYS: [(&str, MediaKind); 6] = [
        ("imageMessage", MediaKind::Image),
        ("audioMessage", MediaKind::Audio),
        ("videoMessage", MediaKind::Video),
        ("ptvMessage", MediaKind::Video),
        ("stickerMessage", MediaKind::Sticker),
        ("documentMessage", MediaKind::Document),
    ];
    KEYS.iter()
        .find_map(|(key, kind)| content.get(*key).map(|value| (*kind, value)))
}

fn unsupported_media_kind(kind: UnsupportedContent) -> Option<MediaKind> {
    match kind {
        UnsupportedContent::Audio => Some(MediaKind::Audio),
        UnsupportedContent::Video => Some(MediaKind::Video),
        UnsupportedContent::Sticker => Some(MediaKind::Sticker),
        _ => None,
    }
}

fn legacy_unsupported_media(kind: MediaKind, content: &Value) -> ReceivedMedia {
    let mime = text_in(content, "mimetype").unwrap_or_default();
    let mut media = received_media(kind, content);
    media.mime = mime;
    media
}

fn default_mime(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Image => "image/jpeg",
        MediaKind::Audio => "audio/ogg",
        MediaKind::Video => "video/mp4",
        MediaKind::Sticker => "image/webp",
        MediaKind::Document => "application/octet-stream",
    }
}

fn is_gif_video(kind: MediaKind, content: &Value) -> bool {
    if kind != MediaKind::Video {
        return false;
    }
    if truthy(content.get("gifPlayback")) {
        return true;
    }
    text_in(content, "mimetype").is_some_and(|mime| {
        let base = mime.split(';').next().unwrap_or_default().trim();
        base.eq_ignore_ascii_case("image/gif")
    })
}

fn received_media(kind: MediaKind, content: &Value) -> ReceivedMedia {
    let mime = text_in(content, "mimetype").unwrap_or_else(|| default_mime(kind).to_owned());
    ReceivedMedia {
        kind,
        mime,
        caption: text_in(content, "caption"),
        name: text_in(content, "fileName"),
        declared_size: declared_size(content),
        duration_ms: declared_duration_ms(content),
        voice: kind == MediaKind::Audio
            && (truthy(content.get("ptt")) || truthy(content.get("voice"))),
        forwarded: is_forwarded(content),
        gif: is_gif_video(kind, content),
    }
}

fn declared_duration_ms(content: &Value) -> Option<u64> {
    let raw = content.get("seconds").or_else(|| content.get("duration"))?;
    let seconds = if let Some(number) = raw.as_u64() {
        number as f64
    } else if let Some(number) = raw.as_i64() {
        if number < 0 {
            return None;
        }
        number as f64
    } else if let Some(number) = raw.as_f64() {
        number
    } else {
        raw.as_str()?.trim().parse::<f64>().ok()?
    };
    if !seconds.is_finite() || seconds < 0.0 {
        return None;
    }
    Some((seconds * 1000.0).round() as u64)
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|value| value != 0.0),
        Some(Value::String(text)) => {
            let lowered = text.trim().to_ascii_lowercase();
            lowered == "true" || lowered == "1"
        }
        _ => false,
    }
}

fn is_forwarded(content: &Value) -> bool {
    let context = content.get("contextInfo");
    let flagged = context
        .and_then(|value| value.get("isForwarded"))
        .is_some_and(|value| truthy(Some(value)));
    let score = context
        .and_then(|value| value.get("forwardingScore"))
        .is_some_and(|value| match value {
            Value::Number(number) => number.as_f64().is_some_and(|value| value > 0.0),
            Value::String(text) => text.trim().parse::<f64>().is_ok_and(|value| value > 0.0),
            _ => false,
        });
    flagged || score || truthy(content.get("isForwarded"))
}

pub fn reaction_record(record: &Value) -> Option<ReactionRecord> {
    let key = record.get("key")?;
    let content = unwrap_message(record.get("message").cloned().unwrap_or(Value::Null));
    let reaction = content.get("reactionMessage")?;
    reaction_details(record, key, reaction)
        .ok()
        .map(ReactionDetails::into_record)
}

struct ReactionDetails {
    envelope_id: String,
    target_id: String,
    target_from_me: bool,
    emoji: String,
    reactor_kind: ReactorKind,
    reactor_phone: Option<String>,
    reactor_lid: Option<String>,
    chat: String,
    chat_alias: Option<String>,
    participant: Option<String>,
    push_name: Option<String>,
    ts_ms: i64,
    precision: TimestampPrecision,
}

impl ReactionDetails {
    fn into_event(self, integration: IntegrationId) -> ReactionEvent {
        ReactionEvent {
            integration,
            envelope_id: self.envelope_id,
            target_id: self.target_id,
            target_from_me: self.target_from_me,
            emoji: self.emoji,
            reactor_kind: self.reactor_kind,
            reactor_phone: self.reactor_phone,
            reactor_lid: self.reactor_lid,
            chat: self.chat,
            chat_alias: self.chat_alias,
            participant: self.participant,
            push_name: self.push_name,
            ts_ms: self.ts_ms,
            precision: self.precision,
        }
    }

    fn into_record(self) -> ReactionRecord {
        ReactionRecord {
            envelope_id: self.envelope_id,
            target_id: self.target_id,
            target_from_me: self.target_from_me,
            emoji: self.emoji,
            reactor_kind: self.reactor_kind,
            reactor_phone: self.reactor_phone,
            reactor_lid: self.reactor_lid,
            chat: self.chat,
            chat_alias: self.chat_alias,
            participant: self.participant,
            push_name: self.push_name,
            ts_ms: self.ts_ms,
            precision: self.precision,
        }
    }
}

fn reaction_details(
    data: &Value,
    envelope_key: &Value,
    reaction: &Value,
) -> Result<ReactionDetails, IgnoreReason> {
    if !reaction.is_object() {
        return Err(IgnoreReason::MalformedReaction);
    }
    let target_key = reaction
        .get("key")
        .filter(|key| key.is_object())
        .ok_or(IgnoreReason::MalformedReaction)?;
    let target_id = text_in(target_key, "id").ok_or(IgnoreReason::MalformedReaction)?;
    let target_jid = text_in(target_key, "remoteJid").ok_or(IgnoreReason::MalformedReaction)?;
    if target_jid == "status@broadcast" {
        return Err(IgnoreReason::StatusBroadcast);
    }
    if target_jid.ends_with("@newsletter") {
        return Err(IgnoreReason::NewsletterSender);
    }
    if !same_chat(envelope_key, target_key) {
        return Err(IgnoreReason::ChatMismatch);
    }
    let envelope_id = text_in(envelope_key, "id").ok_or(IgnoreReason::MissingId)?;
    let (chat, chat_alias, group) = chat_peer(envelope_key).ok_or(IgnoreReason::MissingSender)?;
    let from_me = envelope_key
        .get("fromMe")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let target_from_me = target_key
        .get("fromMe")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let participant = if group {
        text_in(envelope_key, "participant")
    } else {
        None
    };
    let participant_alt = if group {
        text_in(envelope_key, "participantAlt")
    } else {
        None
    };
    let reactor_kind = if from_me {
        ReactorKind::Account
    } else if group {
        ReactorKind::Participant
    } else {
        ReactorKind::Contact
    };
    let (reactor_phone, reactor_lid) = match reactor_kind {
        ReactorKind::Account => {
            if group {
                jid_forms(participant.as_deref(), participant_alt.as_deref())
            } else {
                (None, None)
            }
        }
        ReactorKind::Contact => jid_forms(
            text_in(envelope_key, "remoteJid").as_deref(),
            text_in(envelope_key, "remoteJidAlt").as_deref(),
        ),
        ReactorKind::Participant => {
            if participant.is_none() {
                return Err(IgnoreReason::MissingSender);
            }
            jid_forms(participant.as_deref(), participant_alt.as_deref())
        }
    };
    let emoji = match reaction.get("text") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(_) => return Err(IgnoreReason::MalformedReaction),
    };
    let (ts_ms, precision) = match reaction.get("senderTimestampMs") {
        Some(value) if !value.is_null() => timestamp_precision(value).unwrap_or((
            timestamp_ms(data).ok_or(IgnoreReason::MissingTimestamp)?,
            TimestampPrecision::Seconds,
        )),
        _ => (
            timestamp_ms(data).ok_or(IgnoreReason::MissingTimestamp)?,
            TimestampPrecision::Seconds,
        ),
    };
    let push_name = text_in(data, "pushName").map(|name| name.trim().to_owned());
    Ok(ReactionDetails {
        envelope_id,
        target_id,
        target_from_me,
        emoji,
        reactor_kind,
        reactor_phone,
        reactor_lid,
        chat,
        chat_alias,
        participant,
        push_name,
        ts_ms,
        precision,
    })
}

fn chat_peer(key: &Value) -> Option<(String, Option<String>, bool)> {
    let jid = text_in(key, "remoteJid")?;
    let alt = text_in(key, "remoteJidAlt");
    let group = jid.ends_with("@g.us");
    let effective_jid = if jid.ends_with("@lid") {
        alt.clone().unwrap_or_else(|| jid.clone())
    } else {
        jid.clone()
    };
    let peer = if group {
        jid.clone()
    } else if jid.ends_with("@lid") && effective_jid != jid {
        jid_number(&effective_jid)
    } else if jid.ends_with("@lid") {
        jid.clone()
    } else {
        jid_number(&jid)
    };
    if peer.is_empty() {
        return None;
    }
    let alias = [Some(jid.as_str()), alt.as_deref()]
        .into_iter()
        .flatten()
        .find(|candidate| candidate.ends_with("@lid"))
        .map(str::to_owned);
    Some((peer, alias, group))
}

fn same_chat(envelope: &Value, target: &Value) -> bool {
    let envelope_jid = text_in(envelope, "remoteJid");
    let target_jid = text_in(target, "remoteJid");
    if envelope_jid.is_none() || target_jid.is_none() {
        return false;
    }
    let envelope_forms = [envelope_jid, text_in(envelope, "remoteJidAlt")];
    let target_forms = [target_jid, text_in(target, "remoteJidAlt")];
    envelope_forms.iter().flatten().any(|left| {
        target_forms
            .iter()
            .flatten()
            .any(|right| normalized_jid(left) == normalized_jid(right))
    })
}

fn normalized_jid(jid: &str) -> String {
    let (local, domain) = jid.split_once('@').unwrap_or((jid, ""));
    let local = local.split(':').next().unwrap_or_default();
    if domain.is_empty() {
        local.to_owned()
    } else {
        format!("{local}@{domain}")
    }
}

fn jid_forms(primary: Option<&str>, alt: Option<&str>) -> (Option<String>, Option<String>) {
    let mut phone = None;
    let mut lid = None;
    for jid in primary.into_iter().chain(alt) {
        let jid = jid.trim();
        if jid.is_empty() {
            continue;
        }
        if jid.ends_with("@lid") {
            lid.get_or_insert_with(|| jid.to_owned());
        } else if !jid.ends_with("@g.us")
            && !jid.ends_with("@newsletter")
            && jid != "status@broadcast"
        {
            let digits = jid_number(jid);
            if !digits.is_empty() {
                phone.get_or_insert(digits);
            }
        }
    }
    (phone, lid)
}

fn timestamp_precision(value: &Value) -> Option<(i64, TimestampPrecision)> {
    let raw = long_value(value).or_else(|| {
        let low = value.get("low").and_then(long_value)?;
        let high = value.get("high").and_then(long_value)?;
        let combined = ((high as u64 & 0xFFFF_FFFF) << 32) | (low as u64 & 0xFFFF_FFFF);
        i64::try_from(combined).ok()
    })?;
    if raw <= 0 {
        return None;
    }
    if raw.unsigned_abs() > 10_000_000_000 {
        Some((raw, TimestampPrecision::Milliseconds))
    } else {
        raw.checked_mul(1000)
            .map(|milliseconds| (milliseconds, TimestampPrecision::Seconds))
    }
}

fn long_value(value: &Value) -> Option<i64> {
    if let Some(number) = value.as_i64() {
        return Some(number);
    }
    if let Some(number) = value.as_u64() {
        return i64::try_from(number).ok();
    }
    value
        .as_str()
        .and_then(|text| text.trim().parse::<i64>().ok())
}

pub fn embedded_attachment(name: &str, mime: &str, bytes: &[u8]) -> InboundAttachment {
    InboundAttachment::Bytes {
        name: name.to_owned(),
        mime: mime.to_owned(),
        data_base64: base64::engine::general_purpose::STANDARD.encode(bytes),
    }
}

fn is_state_event(event: &str) -> bool {
    matches!(
        event.to_ascii_lowercase().as_str(),
        "connection.update" | "qrcode.updated" | "connection_update"
    )
}

fn channel_state(body: &Value, event: &str) -> StateEvent {
    let data = body.get("data").cloned().unwrap_or(Value::Null);
    if event.to_ascii_lowercase().starts_with("qrcode") {
        let code = data
            .get("qrcode")
            .and_then(|qrcode| text_in(qrcode, "base64"))
            .or_else(|| text_in(&data, "base64"))
            .unwrap_or_default();
        return StateEvent::Qr {
            code,
            expires_at: None,
        };
    }
    let situation = text_in(&data, "state")
        .or_else(|| text_in(&data, "status"))
        .unwrap_or_default()
        .to_ascii_lowercase();
    match situation.as_str() {
        "open" | "connected" | "conectado" => StateEvent::Connected { since: now_ms() },
        "close" | "closed" | "disconnected" | "desconectado" | "refused" => {
            StateEvent::Disconnected {
                reason: Some("Evolution reported the instance disconnected".to_owned()),
            }
        }
        other => StateEvent::Error {
            code: "connection_state".to_owned(),
            message: format!("connection state `{other}`"),
            transient: true,
        },
    }
}

fn unwrap_message(message: Value) -> Value {
    let mut current = message;
    for _ in 0..4 {
        let next = current
            .get("ephemeralMessage")
            .or_else(|| current.get("viewOnceMessage"))
            .or_else(|| current.get("viewOnceMessageV2"))
            .and_then(|embrulho| embrulho.get("message"))
            .cloned();
        match next {
            Some(next) => current = next,
            None => break,
        }
    }
    current
}

fn unwrap_media_message(message: Value) -> Value {
    let mut current = message;
    for _ in 0..8 {
        let next = current
            .get("ephemeralMessage")
            .or_else(|| current.get("viewOnceMessage"))
            .or_else(|| current.get("viewOnceMessageV2"))
            .or_else(|| current.get("viewOnceMessageV2Extension"))
            .or_else(|| current.get("documentWithCaptionMessage"))
            .and_then(|wrapper| wrapper.get("message"))
            .cloned();
        match next {
            Some(next) => current = next,
            None => break,
        }
    }
    current
}

fn extract_text(content: &Value) -> Option<String> {
    let candidates = [
        content
            .get("conversation")
            .and_then(Value::as_str)
            .map(str::to_owned),
        content
            .get("extendedTextMessage")
            .and_then(|value| text_in(value, "text")),
        content
            .get("imageMessage")
            .and_then(|value| text_in(value, "caption")),
        content
            .get("videoMessage")
            .and_then(|value| text_in(value, "caption")),
        content
            .get("documentMessage")
            .and_then(|value| text_in(value, "caption")),
        content
            .get("buttonsResponseMessage")
            .and_then(|value| text_in(value, "selectedDisplayText")),
        content
            .get("listResponseMessage")
            .and_then(|value| value.get("singleSelectReply"))
            .and_then(|value| text_in(value, "selectedRowId")),
        content
            .get("templateButtonReplyMessage")
            .and_then(|value| text_in(value, "selectedDisplayText")),
    ];
    candidates
        .into_iter()
        .flatten()
        .find(|candidate| !candidate.trim().is_empty())
        .map(|candidate| candidate.trim().to_owned())
}

fn unsupported_attachment(content: &Value) -> Option<(UnsupportedContent, &Value)> {
    const KEYS: [(&str, UnsupportedContent); 11] = [
        ("audioMessage", UnsupportedContent::Audio),
        ("videoMessage", UnsupportedContent::Video),
        ("ptvMessage", UnsupportedContent::Video),
        ("stickerMessage", UnsupportedContent::Sticker),
        ("contactMessage", UnsupportedContent::Contact),
        ("contactsArrayMessage", UnsupportedContent::Contact),
        ("locationMessage", UnsupportedContent::Location),
        ("liveLocationMessage", UnsupportedContent::Location),
        ("pollCreationMessage", UnsupportedContent::Poll),
        ("pollCreationMessageV2", UnsupportedContent::Poll),
        ("pollCreationMessageV3", UnsupportedContent::Poll),
    ];
    KEYS.iter()
        .find_map(|(key, kind)| content.get(*key).map(|value| (*kind, value)))
}

fn supported_mime(mime: &str) -> bool {
    const ACCEPTED: [&str; 6] = [
        "application/pdf",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "application/msword",
        "application/vnd.ms-excel",
    ];
    let lowercase = mime.trim().to_ascii_lowercase();
    lowercase.starts_with("image/") || ACCEPTED.contains(&lowercase.as_str())
}

fn attachment_name(kind: MediaKind, content: &Value, id: &str, mime: &str) -> String {
    if let Some(name) = text_in(content, "fileName") {
        return name;
    }
    let prefix = kind.label();
    let lowercase = mime.trim().to_ascii_lowercase();
    let base = lowercase.split(';').next().unwrap_or_default().trim();
    let extension = match base {
        "image/jpeg" | "image/jpg" => "jpg",
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "application/pdf" => "pdf",
        "application/zip" => "zip",
        "text/plain" => "txt",
        "audio/ogg" => "ogg",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/mp4" | "audio/x-m4a" | "audio/m4a" => "m4a",
        "audio/aac" | "audio/x-aac" => "aac",
        "audio/amr" | "audio/amr-wb" => "amr",
        "audio/wav" | "audio/x-wav" | "audio/wave" => "wav",
        "audio/flac" | "audio/x-flac" => "flac",
        "audio/aiff" | "audio/x-aiff" => "aiff",
        "video/mp4" => "mp4",
        "video/3gpp" => "3gp",
        "video/quicktime" => "mov",
        other => other.rsplit('/').next().unwrap_or("bin"),
    };
    let extension = if extension
        .chars()
        .all(|character| character.is_ascii_alphanumeric())
    {
        extension
    } else {
        "bin"
    };
    format!("{prefix}-{id}.{extension}")
}

pub(crate) fn declared_size(content: &Value) -> Option<u64> {
    let value = content.get("fileLength")?;
    if let Some(number) = value.as_u64() {
        return Some(number);
    }
    if let Some(text) = value.as_str() {
        return text.trim().parse::<u64>().ok();
    }
    let low = value.get("low").and_then(Value::as_i64)? as u64 & 0xFFFF_FFFF;
    let high = value.get("high").and_then(Value::as_i64).unwrap_or(0) as u64 & 0xFFFF_FFFF;
    Some((high << 32) | low)
}

fn timestamp_ms(data: &Value) -> Option<i64> {
    let value = data.get("messageTimestamp")?;
    let seconds = if let Some(number) = value.as_i64() {
        number
    } else {
        let text = value.as_str()?;
        text.trim().parse::<i64>().ok()?
    };
    if seconds <= 0 {
        return None;
    }
    Some(if seconds > 10_000_000_000 {
        seconds
    } else {
        seconds * 1000
    })
}

fn jid_number(jid: &str) -> String {
    let without_suffix = jid.split('@').next().unwrap_or_default();
    let without_device = without_suffix.split(':').next().unwrap_or_default();
    without_device
        .chars()
        .filter(char::is_ascii_digit)
        .collect()
}

fn text_in(value: &Value, field: &str) -> Option<String> {
    value
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .filter(|text| !text.trim().is_empty())
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}
