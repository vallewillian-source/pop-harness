use base64::Engine as _;
use poph_types::{
    InboundReply, REPLY_TEXT_MAX_CHARS, REPLY_THUMBNAIL_MAX_BYTES, ReplyKind, ReplyThumbnail,
};
use serde_json::Value;

pub fn parse_reply(data: &Value) -> Option<InboundReply> {
    let key = data.get("key")?;
    let message = data.get("message")?;
    let content = unwrap(message);
    let context = context_of(content, data)?;
    let external_id = text(context, "stanzaId")?.trim().to_owned();
    if external_id.is_empty() {
        return None;
    }

    let remote_jid = text(key, "remoteJid").unwrap_or_default();
    let remote_alt = text(key, "remoteJidAlt");
    let group = remote_jid.ends_with("@g.us");
    let envelope_peer = peer_address(&remote_jid, remote_alt.as_deref());

    let quoted = context
        .get("quotedMessage")
        .filter(|value| value.is_object());
    let summary = summarize(quoted);
    let peer = quoted_peer(context, &envelope_peer);
    let participant = text(context, "participant");
    let participant_alt = text(context, "participantAlt");
    let from_account = is_from_account(
        context,
        key,
        participant.as_deref(),
        participant_alt.as_deref(),
    );
    let author_address = participant
        .as_deref()
        .map(address_of)
        .filter(|address| !address.is_empty());
    let author_name = author_name(
        data,
        group,
        from_account,
        participant.as_deref(),
        &remote_jid,
        remote_alt.as_deref(),
    );

    Some(InboundReply {
        external_id,
        peer,
        from_account,
        author_address,
        author_name,
        kind: summary.kind,
        text: summary.text,
        duration_ms: summary.duration_ms,
        file_name: summary.file_name,
        mime: summary.mime,
        thumbnail: summary.thumbnail,
    })
}

fn context_of<'a>(content: &'a Value, data: &'a Value) -> Option<&'a Value> {
    let inner = inner_context(content);
    let outer = data.get("contextInfo").filter(|value| value.is_object());
    [inner, outer]
        .into_iter()
        .flatten()
        .find(|context| text(context, "stanzaId").is_some())
}

fn inner_context(content: &Value) -> Option<&Value> {
    const KEYS: [&str; 17] = [
        "extendedTextMessage",
        "imageMessage",
        "videoMessage",
        "ptvMessage",
        "stickerMessage",
        "audioMessage",
        "documentMessage",
        "buttonsResponseMessage",
        "templateButtonReplyMessage",
        "listResponseMessage",
        "locationMessage",
        "liveLocationMessage",
        "contactMessage",
        "contactsArrayMessage",
        "pollCreationMessage",
        "pollCreationMessageV2",
        "pollCreationMessageV3",
    ];
    KEYS.iter().find_map(|name| {
        content
            .get(*name)
            .and_then(|value| value.get("contextInfo"))
            .filter(|value| value.is_object())
    })
}

fn unwrap(mut current: &Value) -> &Value {
    for _ in 0..8 {
        let next = current
            .get("ephemeralMessage")
            .or_else(|| current.get("viewOnceMessage"))
            .or_else(|| current.get("viewOnceMessageV2"))
            .or_else(|| current.get("viewOnceMessageV2Extension"))
            .or_else(|| current.get("documentWithCaptionMessage"))
            .and_then(|wrapper| wrapper.get("message"));
        match next {
            Some(next) => current = next,
            None => break,
        }
    }
    current
}

struct Summary {
    kind: ReplyKind,
    text: Option<String>,
    duration_ms: Option<i64>,
    file_name: Option<String>,
    mime: Option<String>,
    thumbnail: Option<ReplyThumbnail>,
}

impl Summary {
    fn bare(kind: ReplyKind) -> Self {
        Self {
            kind,
            text: None,
            duration_ms: None,
            file_name: None,
            mime: None,
            thumbnail: None,
        }
    }
}

fn summarize(quoted: Option<&Value>) -> Summary {
    let Some(quoted) = quoted else {
        return Summary::bare(ReplyKind::Other);
    };
    let content = unwrap(quoted);
    if let Some(conversation) = content.get("conversation").and_then(Value::as_str) {
        let mut summary = Summary::bare(ReplyKind::Text);
        summary.text = capped(conversation);
        return summary;
    }
    let media = [
        ("imageMessage", Media::Image),
        ("videoMessage", Media::Video),
        ("ptvMessage", Media::Ptv),
        ("stickerMessage", Media::Sticker),
        ("audioMessage", Media::Audio),
        ("documentMessage", Media::Document),
    ];
    for (name, media) in media {
        if let Some(inner) = content.get(name) {
            return media_summary(media, inner);
        }
    }
    if let Some(inner) = content.get("extendedTextMessage") {
        let mut summary = Summary::bare(ReplyKind::Text);
        summary.text = text(inner, "text").as_deref().and_then(capped);
        return summary;
    }
    for name in ["buttonsResponseMessage", "templateButtonReplyMessage"] {
        if let Some(inner) = content.get(name) {
            let mut summary = Summary::bare(ReplyKind::Text);
            summary.text = text(inner, "selectedDisplayText")
                .as_deref()
                .and_then(capped);
            return summary;
        }
    }
    if let Some(inner) = content.get("listResponseMessage") {
        let mut summary = Summary::bare(ReplyKind::Text);
        summary.text = inner
            .get("singleSelectReply")
            .and_then(|value| text(value, "selectedRowId"))
            .or_else(|| text(inner, "title"))
            .as_deref()
            .and_then(capped);
        return summary;
    }
    if content.get("locationMessage").is_some() || content.get("liveLocationMessage").is_some() {
        return Summary::bare(ReplyKind::Location);
    }
    if content.get("contactMessage").is_some() || content.get("contactsArrayMessage").is_some() {
        return Summary::bare(ReplyKind::Contact);
    }
    for name in [
        "pollCreationMessage",
        "pollCreationMessageV2",
        "pollCreationMessageV3",
    ] {
        if let Some(inner) = content.get(name) {
            let mut summary = Summary::bare(ReplyKind::Poll);
            summary.text = text(inner, "name").as_deref().and_then(capped);
            return summary;
        }
    }
    Summary::bare(ReplyKind::Other)
}

enum Media {
    Image,
    Video,
    Ptv,
    Sticker,
    Audio,
    Document,
}

fn media_summary(media: Media, inner: &Value) -> Summary {
    let timed = matches!(media, Media::Video | Media::Ptv | Media::Audio);
    let kind = match media {
        Media::Image => ReplyKind::Image,
        Media::Video => {
            if is_gif(inner) {
                ReplyKind::Gif
            } else {
                ReplyKind::Video
            }
        }
        Media::Ptv => ReplyKind::Video,
        Media::Sticker => ReplyKind::Sticker,
        Media::Audio => {
            if truthy(inner.get("ptt")) || truthy(inner.get("voice")) {
                ReplyKind::Voice
            } else {
                ReplyKind::Audio
            }
        }
        Media::Document => ReplyKind::Document,
    };
    Summary {
        kind,
        text: text(inner, "caption").as_deref().and_then(capped),
        duration_ms: if timed { duration_ms(inner) } else { None },
        file_name: text(inner, "fileName"),
        mime: text(inner, "mimetype"),
        thumbnail: thumbnail(inner),
    }
}

fn is_gif(inner: &Value) -> bool {
    if truthy(inner.get("gifPlayback")) {
        return true;
    }
    text(inner, "mimetype").is_some_and(|mime| {
        let base = mime.split(';').next().unwrap_or_default().trim();
        base.eq_ignore_ascii_case("image/gif")
    })
}

fn thumbnail(inner: &Value) -> Option<ReplyThumbnail> {
    let bytes = thumbnail_bytes(inner.get("jpegThumbnail")?)?;
    if bytes.is_empty() || bytes.len() > REPLY_THUMBNAIL_MAX_BYTES {
        return None;
    }
    Some(ReplyThumbnail {
        mime: "image/jpeg".to_owned(),
        data: base64::engine::general_purpose::STANDARD.encode(bytes),
    })
}

fn thumbnail_bytes(value: &Value) -> Option<Vec<u8>> {
    match value {
        Value::String(text) => {
            let cleaned: String = text
                .chars()
                .filter(|character| !character.is_whitespace())
                .collect();
            base64::engine::general_purpose::STANDARD
                .decode(cleaned)
                .ok()
        }
        Value::Array(items) => byte_array(items),
        Value::Object(map) => {
            if map.get("type").and_then(Value::as_str) == Some("Buffer") {
                map.get("data")?
                    .as_array()
                    .and_then(|items| byte_array(items))
            } else {
                indexed_object(map)
            }
        }
        _ => None,
    }
}

fn byte_array(items: &[Value]) -> Option<Vec<u8>> {
    if items.is_empty() || items.len() > REPLY_THUMBNAIL_MAX_BYTES {
        return None;
    }
    let mut bytes = Vec::with_capacity(items.len());
    for item in items {
        let byte = item.as_u64()?;
        if byte > 255 {
            return None;
        }
        bytes.push(byte as u8);
    }
    Some(bytes)
}

fn indexed_object(map: &serde_json::Map<String, Value>) -> Option<Vec<u8>> {
    if map.is_empty() || map.len() > REPLY_THUMBNAIL_MAX_BYTES {
        return None;
    }
    let mut indexed = Vec::with_capacity(map.len());
    for (key, value) in map {
        let index: usize = key.parse().ok()?;
        let byte = value.as_u64()?;
        if byte > 255 {
            return None;
        }
        indexed.push((index, byte as u8));
    }
    indexed.sort_by_key(|(index, _)| *index);
    if indexed
        .iter()
        .enumerate()
        .any(|(position, (index, _))| *index != position)
    {
        return None;
    }
    Some(indexed.into_iter().map(|(_, byte)| byte).collect())
}

fn duration_ms(inner: &Value) -> Option<i64> {
    let raw = inner.get("seconds").or_else(|| inner.get("duration"))?;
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
    i64::try_from((seconds * 1000.0).round() as u64).ok()
}

fn capped(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(REPLY_TEXT_MAX_CHARS).collect())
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

fn text(value: &Value, field: &str) -> Option<String> {
    value
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .filter(|text| !text.trim().is_empty())
}

fn quoted_peer(context: &Value, envelope_peer: &str) -> Option<String> {
    let remote = text(context, "remoteJid")?;
    if remote == "status@broadcast" {
        return Some(remote);
    }
    let address = peer_address(&remote, text(context, "remoteJidAlt").as_deref());
    if address.is_empty() || address == envelope_peer {
        None
    } else {
        Some(address)
    }
}

fn is_from_account(
    context: &Value,
    key: &Value,
    participant: Option<&str>,
    participant_alt: Option<&str>,
) -> bool {
    if truthy(context.get("fromMe")) {
        return true;
    }
    let remote_jid = text(key, "remoteJid").unwrap_or_default();
    let remote_alt = text(key, "remoteJidAlt");
    let group = remote_jid.ends_with("@g.us");
    let envelope_from_me = truthy(key.get("fromMe"));
    let author_forms = forms([participant, participant_alt]);
    if author_forms.is_empty() {
        return false;
    }
    if group {
        if !envelope_from_me {
            return false;
        }
        let own = forms([
            text(key, "participant").as_deref(),
            text(key, "participantAlt").as_deref(),
        ]);
        return author_forms.iter().any(|form| own.contains(form));
    }
    let peer_forms = forms([Some(remote_jid.as_str()), remote_alt.as_deref()]);
    if peer_forms.is_empty() {
        return false;
    }
    let plausible = participant.is_some_and(|value| {
        let value = value.trim();
        value.contains('@')
            || (!value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()))
    });
    plausible && !author_forms.iter().any(|form| peer_forms.contains(form))
}

fn author_name(
    data: &Value,
    group: bool,
    from_account: bool,
    participant: Option<&str>,
    remote_jid: &str,
    remote_alt: Option<&str>,
) -> Option<String> {
    if group || from_account {
        return None;
    }
    if let Some(participant) = participant {
        let author_forms = forms([Some(participant), None]);
        let peer_forms = forms([Some(remote_jid), remote_alt]);
        if !author_forms.iter().any(|form| peer_forms.contains(form)) {
            return None;
        }
    }
    text(data, "pushName").map(|name| name.trim().to_owned())
}

fn forms(values: [Option<&str>; 2]) -> Vec<String> {
    values
        .into_iter()
        .flatten()
        .map(normalized)
        .filter(|value| !value.is_empty())
        .collect()
}

fn peer_address(jid: &str, alt: Option<&str>) -> String {
    let jid = normalized(jid);
    if jid.is_empty() {
        return jid;
    }
    if jid.ends_with("@g.us") || jid == "status@broadcast" {
        return jid;
    }
    if jid.ends_with("@lid") {
        return match alt {
            Some(alt) if !alt.trim().is_empty() => jid_number(alt),
            _ => jid,
        };
    }
    jid_number(&jid)
}

fn address_of(jid: &str) -> String {
    let normalized = normalized(jid);
    if normalized.ends_with("@lid")
        || normalized.ends_with("@g.us")
        || normalized.ends_with("@newsletter")
        || normalized == "status@broadcast"
    {
        normalized
    } else {
        jid_number(&normalized)
    }
}

fn normalized(jid: &str) -> String {
    let trimmed = jid.trim();
    let (local, domain) = trimmed.split_once('@').unwrap_or((trimmed, ""));
    let local = local.split(':').next().unwrap_or_default();
    if domain.is_empty() {
        local.to_owned()
    } else {
        format!("{local}@{domain}")
    }
}

fn jid_number(jid: &str) -> String {
    let without_suffix = jid.split('@').next().unwrap_or_default();
    let without_device = without_suffix.split(':').next().unwrap_or_default();
    without_device
        .chars()
        .filter(char::is_ascii_digit)
        .collect()
}
