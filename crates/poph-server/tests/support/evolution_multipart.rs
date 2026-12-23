use axum::http::{HeaderMap, header::CONTENT_TYPE};
use base64::Engine as _;
use serde_json::{Map, Value};

pub fn evolution_body(headers: &HeaderMap, bytes: &[u8]) -> Value {
    let content_type = headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if content_type.starts_with("application/json") {
        return serde_json::from_slice(bytes).unwrap_or(Value::Null);
    }
    if let Some(boundary) = content_type.split("boundary=").nth(1) {
        let boundary = boundary.trim().trim_matches('"');
        if let Some(value) = parse_multipart(bytes, boundary) {
            return value;
        }
    }
    Value::Null
}

fn parse_multipart(bytes: &[u8], boundary: &str) -> Option<Value> {
    let delimiter = format!("--{boundary}");
    let delimiter = delimiter.as_bytes();
    let mut object = Map::new();
    let mut position = find(bytes, delimiter, 0)? + delimiter.len();
    loop {
        if bytes.get(position..position + 2) == Some(b"--") {
            break;
        }
        if bytes.get(position..position + 2) == Some(b"\r\n") {
            position += 2;
        }
        let header_end = find(bytes, b"\r\n\r\n", position)?;
        let headers = &bytes[position..header_end];
        let body_start = header_end + 4;
        let next = find(bytes, delimiter, body_start)?;
        let mut body_end = next;
        if body_end >= body_start + 2 && &bytes[body_end - 2..body_end] == b"\r\n" {
            body_end -= 2;
        }
        let content = &bytes[body_start..body_end];
        let name = attr(headers, "name")?;
        if name == "file" {
            object.insert(
                "media".to_owned(),
                Value::String(base64::engine::general_purpose::STANDARD.encode(content)),
            );
            if let Some(file_name) = attr(headers, "filename") {
                object.insert("file_name".to_owned(), Value::String(file_name));
            }
        } else {
            object.insert(
                name,
                Value::String(String::from_utf8_lossy(content).into_owned()),
            );
        }
        position = next + delimiter.len();
    }
    Some(Value::Object(object))
}

fn find(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    haystack
        .get(from..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|offset| offset + from)
}

fn attr(headers: &[u8], name: &str) -> Option<String> {
    let text = String::from_utf8_lossy(headers);
    let needle = format!("{name}=\"");
    let start = text.find(&needle)? + needle.len();
    let rest = &text[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_owned())
}
