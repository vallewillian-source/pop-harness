use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use rmcp::model::{CallToolResult, ContentBlock, ResourceContents};
use serde_json::{Map, Value, json};

use crate::catalogue::spec::ToolSpec;
use crate::executor::ApiResponse;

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

fn sanitize_untrusted(text: &str) -> String {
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

fn fence_text(text: &str, field: &str) -> String {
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

pub fn shape_json(
    spec: &ToolSpec,
    value: Value,
    format: ResponseFormat,
    config: &ShapingConfig,
) -> CallToolResult {
    let shaped = if format == ResponseFormat::Concise && !spec.concise_fields.is_empty() {
        strip_fields(value, &spec.concise_fields)
    } else {
        value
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
