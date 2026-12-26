use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use rmcp::model::{CallToolResult, ContentBlock, ResourceContents};
use serde_json::{Map, Value, json};

use crate::catalogue::spec::ToolSpec;
use crate::executor::ApiResponse;

const REDACTED: &str = "[redacted]";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShapingConfig {
    pub max_result_chars: usize,
    pub max_inline_bytes: usize,
}

impl Default for ShapingConfig {
    fn default() -> Self {
        Self {
            max_result_chars: 24_000,
            max_inline_bytes: 1024 * 1024,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResponseFormat {
    Concise,
    #[default]
    Detailed,
}

impl ResponseFormat {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "concise" => Some(ResponseFormat::Concise),
            "detailed" => Some(ResponseFormat::Detailed),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ResponseFormat::Concise => "concise",
            ResponseFormat::Detailed => "detailed",
        }
    }
}

pub fn tool_error(message: impl Into<String>) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message.into())])
}

fn normalize_content_type(content_type: &str) -> String {
    content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

fn strip_fields(value: Value, fields: &[String]) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, child) in map {
                if fields.iter().any(|field| field == &key) {
                    continue;
                }
                out.insert(key, strip_fields(child, fields));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|item| strip_fields(item, fields))
                .collect(),
        ),
        other => other,
    }
}

fn sanitize_field_name(field: &str) -> String {
    let cleaned: String = field
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '_' || character == '-' {
                character
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "field".to_string()
    } else {
        cleaned
    }
}

pub(crate) fn sanitize_untrusted(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < text.len() {
        if text.as_bytes()[index] == b'<' {
            let rest = &lower[index..];
            if rest.starts_with("<untrusted-data") || rest.starts_with("</untrusted-data") {
                out.push_str("&lt;");
                index += 1;
                continue;
            }
        }
        let character = text[index..].chars().next().unwrap_or('\u{fffd}');
        out.push(character);
        index += character.len_utf8();
    }
    out
}

pub(crate) fn fence_text(text: &str, field: &str) -> String {
    let safe = sanitize_untrusted(text);
    format!(
        "<untrusted-data field=\"{}\">\n{}\n</untrusted-data>",
        sanitize_field_name(field),
        safe
    )
}

fn fence_value(value: &Value, fields: &[String], active: Option<&str>) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, child) in map {
                let next_active = if fields.iter().any(|field| field == key) {
                    Some(key.as_str())
                } else {
                    active
                };
                out.insert(key.clone(), fence_value(child, fields, next_active));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| fence_value(item, fields, active))
                .collect(),
        ),
        Value::String(text) => match active {
            Some(field) => Value::String(fence_text(text, field)),
            None => Value::String(text.clone()),
        },
        other => other.clone(),
    }
}

fn find_next_cursor(value: &Value, spec: &ToolSpec) -> Option<String> {
    let candidates: Vec<&str> = match spec.shaping.cursor_field.as_deref() {
        Some(field) => vec![field],
        None => vec!["next_cursor", "nextCursor"],
    };
    for field in candidates {
        if let Some(cursor) = value.get(field).and_then(Value::as_str)
            && !cursor.is_empty()
        {
            return Some(cursor.to_string());
        }
    }
    None
}

fn truncate_with_hint(
    text: String,
    value: &Value,
    spec: &ToolSpec,
    max_result_chars: usize,
) -> String {
    let total = text.chars().count();
    if total <= max_result_chars {
        return text;
    }
    let hint = match find_next_cursor(value, spec) {
        Some(cursor) => {
            let argument = spec.shaping.cursor_argument.as_deref().unwrap_or("cursor");
            let field = spec
                .shaping
                .cursor_field
                .as_deref()
                .unwrap_or("next_cursor");
            format!(
                " {field}=\"{cursor}\"; call `{}` again with `{argument}=\"{cursor}\"` to continue.",
                spec.name
            )
        }
        None => " Narrow the query or use a smaller limit to see the remaining data.".to_string(),
    };
    let marker = format!("\n[mcp] result truncated at {max_result_chars} characters.{hint}\n");
    let marker_len = marker.chars().count();
    if max_result_chars <= marker_len {
        return marker.chars().take(max_result_chars).collect();
    }
    let keep = max_result_chars - marker_len;
    let prefix: String = text.chars().take(keep).collect();
    format!("{prefix}{marker}")
}

fn text_result(text: &str, config: &ShapingConfig) -> CallToolResult {
    let total = text.chars().count();
    let clipped = if total > config.max_result_chars {
        let marker = format!(
            "\n[mcp] result truncated at {} characters.\n",
            config.max_result_chars
        );
        let marker_len = marker.chars().count();
        if config.max_result_chars <= marker_len {
            marker.chars().take(config.max_result_chars).collect()
        } else {
            let keep = config.max_result_chars - marker_len;
            format!("{}{}", text.chars().take(keep).collect::<String>(), marker)
        }
    } else {
        text.to_string()
    };
    CallToolResult::success(vec![ContentBlock::text(clipped)])
}

fn key_words(key: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut previous_lower = false;
    for character in key.chars() {
        if !character.is_ascii_alphanumeric() {
            if !current.is_empty() {
                words.push(current.to_ascii_lowercase());
                current.clear();
            }
            previous_lower = false;
            continue;
        }
        if character.is_ascii_uppercase() && previous_lower && !current.is_empty() {
            words.push(current.to_ascii_lowercase());
            current.clear();
        }
        current.push(character);
        previous_lower = character.is_ascii_lowercase() || character.is_ascii_digit();
    }
    if !current.is_empty() {
        words.push(current.to_ascii_lowercase());
    }
    words
}

fn is_sensitive_key(key: &str) -> bool {
    let normalized: String = key
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .map(|character| character.to_ascii_lowercase())
        .collect();
    if normalized.is_empty() || matches!(normalized.as_str(), "hassecret" | "secretsfilled") {
        return false;
    }
    if normalized == "apikey" || normalized.ends_with("apikey") {
        return true;
    }
    let words = key_words(key);
    if words.iter().any(|word| {
        matches!(
            word.as_str(),
            "secret"
                | "secrets"
                | "token"
                | "tokens"
                | "password"
                | "passwd"
                | "pwd"
                | "passphrase"
                | "credential"
                | "credentials"
                | "authorization"
                | "bearer"
        )
    }) {
        return true;
    }
    words.windows(2).any(|pair| {
        matches!(
            (pair[0].as_str(), pair[1].as_str()),
            ("api", "key")
                | ("access", "key")
                | ("private", "key")
                | ("signing", "key")
                | ("encryption", "key")
                | ("auth", "key")
        )
    })
}

fn redact_sensitive(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, child) in map {
                if is_sensitive_key(&key) {
                    out.insert(key, Value::String(REDACTED.to_string()));
                } else {
                    out.insert(key, redact_sensitive(child));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.into_iter().map(redact_sensitive).collect()),
        other => other,
    }
}

enum ImageField {
    Absent,
    CodeOnly,
    Invalid,
    Raw(String),
}

fn take_image_field(value: &mut Value, field: &str) -> Option<Value> {
    let parts: Vec<&str> = field.split('.').collect();
    let (last, parents) = parts.split_last()?;
    let mut current = value;
    for part in parents {
        current = current.get_mut(*part)?;
    }
    current.as_object_mut()?.remove(*last)
}

fn decode_base64(encoded: &str) -> Option<Vec<u8>> {
    let cleaned: String = encoded
        .chars()
        .filter(|character| !character.is_ascii_whitespace())
        .collect();
    if cleaned.is_empty() {
        return None;
    }
    STANDARD
        .decode(&cleaned)
        .ok()
        .or_else(|| STANDARD_NO_PAD.decode(&cleaned).ok())
        .or_else(|| URL_SAFE.decode(&cleaned).ok())
        .or_else(|| URL_SAFE_NO_PAD.decode(&cleaned).ok())
}

fn parse_image_data(raw: &str) -> Option<(String, Vec<u8>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (mime, encoded) = if let Some(rest) = trimmed.strip_prefix("data:") {
        let (header, payload) = rest.split_once(',')?;
        let header = header.trim().to_ascii_lowercase();
        let format = header.strip_suffix(";base64")?;
        let declared = format.split(';').next().unwrap_or_default().trim();
        let mime = if declared.is_empty() {
            "image/png"
        } else if declared.starts_with("image/") {
            declared
        } else {
            return None;
        };
        (mime.to_owned(), payload.trim())
    } else {
        ("image/png".to_string(), trimmed)
    };
    let decoded = decode_base64(encoded)?;
    if decoded.is_empty() {
        return None;
    }
    Some((mime, decoded))
}

fn shape_image_json(
    spec: &ToolSpec,
    value: Value,
    image: ImageField,
    format: ResponseFormat,
    config: &ShapingConfig,
) -> CallToolResult {
    let parsed = match &image {
        ImageField::Raw(raw) => parse_image_data(raw),
        _ => None,
    };
    let mut shaped = if spec.shaping.redact_sensitive {
        redact_sensitive(value)
    } else {
        value
    };
    if format == ResponseFormat::Concise && !spec.concise_fields.is_empty() {
        shaped = strip_fields(shaped, &spec.concise_fields);
    }
    if !spec.shaping.omitted_fields.is_empty() {
        shaped = strip_fields(shaped, &spec.shaping.omitted_fields);
    }
    let note =
        spec.shaping.image_note.as_deref().unwrap_or(
            "The image content is short-lived; use it now and do not store or share it.",
        );
    let mut blocks = Vec::new();
    let mut placeholder: Option<String> = None;
    let mut metadata: Option<Value> = None;
    match parsed {
        Some((mime, decoded)) if decoded.len() <= config.max_inline_bytes => {
            blocks.push(ContentBlock::image(STANDARD.encode(&decoded), mime));
        }
        Some((mime, decoded)) => {
            placeholder = Some(format!(
                "[mcp] binary response ({mime}, {} bytes) exceeds max_inline_bytes ({}); not inlined.",
                decoded.len(),
                config.max_inline_bytes
            ));
            metadata = Some(json!({
                "included": false,
                "content_type": mime,
                "size": decoded.len(),
                "inlined": false,
                "reason": "exceeds_max_inline_bytes"
            }));
        }
        None => match image {
            ImageField::Raw(_) | ImageField::Invalid => {
                placeholder = Some(
                    "[mcp] image content could not be decoded and was not included.".to_string(),
                );
                metadata = Some(json!({
                    "included": false,
                    "inlined": false,
                    "reason": "invalid_encoding"
                }));
            }
            ImageField::Absent | ImageField::CodeOnly => {}
        },
    }
    if let Some(metadata) = metadata {
        if shaped.is_object() {
            if let Some(map) = shaped.as_object_mut() {
                map.insert("image".to_string(), metadata);
            }
        } else {
            shaped = json!({"response": shaped, "image": metadata});
        }
    }
    let fenced = fence_value(&shaped, &spec.untrusted_fields, None);
    let serialized = serde_json::to_string_pretty(&fenced).unwrap_or_else(|_| "null".to_string());
    let mut text = note.to_string();
    if let Some(placeholder) = placeholder {
        text.push('\n');
        text.push_str(&placeholder);
    }
    text.push('\n');
    text.push_str(&serialized);
    let text = truncate_with_hint(text, &shaped, spec, config.max_result_chars);
    blocks.push(ContentBlock::text(text));
    let mut result = CallToolResult::success(blocks);
    result.structured_content = Some(shaped);
    result
}

pub fn shape_json(
    spec: &ToolSpec,
    mut value: Value,
    format: ResponseFormat,
    config: &ShapingConfig,
) -> CallToolResult {
    if let Some(field) = spec.shaping.image_field.as_deref() {
        let image = match take_image_field(&mut value, field) {
            None => ImageField::Absent,
            Some(Value::Null) => ImageField::CodeOnly,
            Some(Value::String(text)) if text.trim().is_empty() => ImageField::CodeOnly,
            Some(Value::String(text)) => ImageField::Raw(text),
            Some(_) => ImageField::Invalid,
        };
        return shape_image_json(spec, value, image, format, config);
    }
    let value = if spec.shaping.redact_sensitive {
        redact_sensitive(value)
    } else {
        value
    };
    let shaped = if format == ResponseFormat::Concise && !spec.concise_fields.is_empty() {
        strip_fields(value, &spec.concise_fields)
    } else {
        value
    };
    let shaped = if spec.shaping.omitted_fields.is_empty() {
        shaped
    } else {
        strip_fields(shaped, &spec.shaping.omitted_fields)
    };
    let fenced = fence_value(&shaped, &spec.untrusted_fields, None);
    let serialized = serde_json::to_string_pretty(&fenced).unwrap_or_else(|_| "null".to_string());
    let text = truncate_with_hint(serialized, &shaped, spec, config.max_result_chars);
    let mut result = CallToolResult::success(vec![ContentBlock::text(text)]);
    result.structured_content = Some(shaped);
    result
}

fn shape_binary(
    spec: &ToolSpec,
    content_type: &str,
    body: &[u8],
    config: &ShapingConfig,
) -> CallToolResult {
    let mime = if content_type.is_empty() {
        "application/octet-stream"
    } else {
        content_type
    };
    if body.len() > config.max_inline_bytes {
        let text = format!(
            "[mcp] binary response ({mime}, {} bytes) exceeds max_inline_bytes ({}); not inlined.",
            body.len(),
            config.max_inline_bytes
        );
        let mut result = CallToolResult::success(vec![ContentBlock::text(text)]);
        result.structured_content = Some(json!({
            "content_type": mime,
            "size": body.len(),
            "inlined": false
        }));
        return result;
    }
    let encoded = STANDARD.encode(body);
    if mime.starts_with("image/") {
        CallToolResult::success(vec![ContentBlock::image(encoded, mime.to_string())])
    } else {
        let uri = format!("poph://tools/{}/response", spec.name);
        let resource = ResourceContents::blob(encoded, uri).with_mime_type(mime.to_string());
        CallToolResult::success(vec![ContentBlock::resource(resource)])
    }
}

pub fn shape_response(
    spec: &ToolSpec,
    response: &ApiResponse,
    format: ResponseFormat,
    config: &ShapingConfig,
) -> CallToolResult {
    if !response.is_success() {
        return shape_http_error(response.status, &response.body);
    }
    let content_type = response
        .content_type
        .as_deref()
        .map(normalize_content_type)
        .unwrap_or_default();
    if content_type.starts_with("image/") {
        return shape_binary(spec, &content_type, &response.body, config);
    }
    if content_type.starts_with("text/") {
        let text = String::from_utf8_lossy(&response.body);
        if content_type.starts_with("text/event-stream")
            && let Some(field) = spec.untrusted_fields.first()
        {
            return text_result(&fence_text(&text, field), config);
        }
        return text_result(&text, config);
    }
    if content_type.contains("json") || content_type.is_empty() {
        if response.body.is_empty() {
            return CallToolResult::success(vec![ContentBlock::text("")]);
        }
        match serde_json::from_slice::<Value>(&response.body) {
            Ok(value) => return shape_json(spec, value, format, config),
            Err(_) if content_type.contains("json") => {
                return tool_error("the API returned an invalid JSON body");
            }
            Err(_) => return shape_binary(spec, &content_type, &response.body, config),
        }
    }
    shape_binary(spec, &content_type, &response.body, config)
}

fn sanitize_error_message(message: &str) -> String {
    let mut out = String::new();
    let mut rest = message;
    while let Some(index) = rest.find("Bearer ") {
        out.push_str(&rest[..index]);
        out.push_str("Bearer [redacted]");
        let after = &rest[index + "Bearer ".len()..];
        let end = after
            .find(|character: char| {
                character.is_whitespace() || matches!(character, ',' | ';' | '"' | '\'')
            })
            .unwrap_or(after.len());
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

fn extract_api_message(body: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let message = value
        .get("error")
        .and_then(|error| error.get("message"))
        .and_then(Value::as_str)
        .or_else(|| value.get("message").and_then(Value::as_str))
        .or_else(|| value.get("error").and_then(Value::as_str))?;
    let trimmed = message.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(sanitize_error_message(trimmed))
    }
}

fn status_fallback(status: u16) -> &'static str {
    match status {
        400 => "bad request",
        401 => "unauthorized",
        403 => "forbidden",
        404 => "not found",
        409 => "conflict",
        412 => "precondition failed",
        413 => "payload too large",
        422 => "unprocessable entity",
        429 => "too many requests",
        500 => "internal error",
        502 => "bad gateway",
        503 => "service unavailable",
        504 => "gateway timeout",
        _ => "request failed",
    }
}

pub fn shape_http_error(status: u16, body: &[u8]) -> CallToolResult {
    let message = extract_api_message(body).unwrap_or_else(|| status_fallback(status).to_string());
    tool_error(format!("HTTP {status}: {message}"))
}
