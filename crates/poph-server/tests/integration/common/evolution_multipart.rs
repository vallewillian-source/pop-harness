use axum::http::{HeaderMap, header::CONTENT_TYPE};
use base64::Engine as _;
use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq)]
pub enum SendOutcome {
    Quoted(Value),
    WithoutQuote,
    Rejected { status: u16, reason: &'static str },
}

impl SendOutcome {
    pub fn status(&self) -> u16 {
        match self {
            SendOutcome::Quoted(_) | SendOutcome::WithoutQuote => 200,
            SendOutcome::Rejected { status, .. } => *status,
        }
    }

    pub fn quoted(&self) -> Option<&Value> {
        match self {
            SendOutcome::Quoted(value) => Some(value),
            _ => None,
        }
    }
}

pub fn owner_phone_body(instance: &str, owner_jid: &str) -> Value {
    serde_json::json!({
        "instance": {
            "instanceName": instance,
            "ownerJid": owner_jid,
        }
    })
}

pub fn evolution_body(headers: &HeaderMap, bytes: &[u8]) -> Value {
    let content_type = content_type(headers);
    if content_type.starts_with("application/json") {
        return serde_json::from_slice(bytes).unwrap_or(Value::Null);
    }
    if let Some(boundary) = boundary(&content_type)
        && let Some(value) = parse_multipart(bytes, boundary)
    {
        return value;
    }
    Value::Null
}

pub fn simulate_send(headers: &HeaderMap, bytes: &[u8]) -> SendOutcome {
    let content_type = content_type(headers);
    if content_type.starts_with("application/json") {
        return simulate_json(bytes);
    }
    if content_type.starts_with("multipart/form-data")
        && let Some(boundary) = boundary(&content_type)
        && let Some(fields) = multipart_fields(bytes, boundary)
    {
        return simulate_multipart(&fields);
    }
    SendOutcome::Rejected {
        status: 400,
        reason: "the request body is neither JSON nor a multipart form",
    }
}

fn content_type(headers: &HeaderMap) -> String {
    headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned()
}

fn boundary(content_type: &str) -> Option<&str> {
    content_type.split("boundary=").nth(1).map(|value| {
        value
            .split(';')
            .next()
            .unwrap_or(value)
            .trim()
            .trim_matches('"')
    })
}

fn simulate_json(bytes: &[u8]) -> SendOutcome {
    let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
        return SendOutcome::Rejected {
            status: 400,
            reason: "the JSON body is invalid",
        };
    };
    let Some(quoted) = value.get("quoted") else {
        return SendOutcome::WithoutQuote;
    };
    if quoted.is_string() {
        return SendOutcome::Rejected {
            status: 400,
            reason: "the quoted field is JSON text",
        };
    }
    let Some(object) = quoted.as_object() else {
        return SendOutcome::WithoutQuote;
    };
    if object.get("fromMe").is_some()
        || object
            .get("key")
            .and_then(Value::as_object)
            .is_some_and(|key| key.get("fromMe").is_some())
    {
        return SendOutcome::Rejected {
            status: 400,
            reason: "the quoted key carries fromMe",
        };
    }
    let Some(key) = object.get("key").and_then(Value::as_object) else {
        return SendOutcome::WithoutQuote;
    };
    let has_id = key.get("id").and_then(Value::as_str).is_some();
    let has_complete_key = has_id
        && key.get("remoteJid").and_then(Value::as_str).is_some()
        && key.get("participant").and_then(Value::as_str).is_some();
    let has_message = object
        .get("message")
        .and_then(Value::as_object)
        .is_some_and(|message| !message.is_empty());
    if has_complete_key && has_message {
        SendOutcome::Quoted(Value::Object(object.clone()))
    } else if has_id {
        SendOutcome::WithoutQuote
    } else {
        SendOutcome::Rejected {
            status: 400,
            reason: "the quoted key has no id",
        }
    }
}

fn simulate_multipart(fields: &[(String, String)]) -> SendOutcome {
    if fields
        .iter()
        .any(|(name, value)| name == "quoted" && value.trim_start().starts_with('{'))
    {
        return SendOutcome::Rejected {
            status: 500,
            reason: "the quoted field is JSON text in a multipart body",
        };
    }
    if fields.iter().any(|(name, _)| {
        name == "fromMe" || name == "quoted[fromMe]" || name == "quoted[key][fromMe]"
    }) {
        return SendOutcome::Rejected {
            status: 400,
            reason: "fromMe is not accepted as a field",
        };
    }
    if !fields.iter().any(|(name, _)| name.starts_with("quoted[")) {
        return SendOutcome::WithoutQuote;
    }
    let has = |wanted: &str| fields.iter().any(|(name, _)| name == wanted);
    if !has("quoted[key][id]") {
        return SendOutcome::Rejected {
            status: 400,
            reason: "the quoted key has no id",
        };
    }
    let has_remote = has("quoted[key][remoteJid]");
    let has_participant = has("quoted[key][participant]");
    let has_message = fields
        .iter()
        .any(|(name, _)| name.starts_with("quoted[message]["));
    if has_remote && has_participant && has_message {
        SendOutcome::Quoted(nested_quoted(fields))
    } else if !has_message && !has_remote && !has_participant {
        SendOutcome::WithoutQuote
    } else {
        SendOutcome::Rejected {
            status: 400,
            reason: "the quoted block is incomplete",
        }
    }
}

fn nested_quoted(fields: &[(String, String)]) -> Value {
    let mut root = Map::new();
    for (name, value) in fields {
        let Some(segments) = bracket_segments(name) else {
            continue;
        };
        let Some((first, rest)) = segments.split_first() else {
            continue;
        };
        if first != "quoted" {
            continue;
        }
        let Some(head) = rest.first() else {
            continue;
        };
        let Some(tail) = rest.get(1..) else {
            continue;
        };
        insert_nested(&mut root, head, tail, Value::String(value.clone()));
    }
    Value::Object(root)
}

fn insert_nested(root: &mut Map<String, Value>, head: &str, tail: &[String], value: Value) {
    if tail.is_empty() {
        root.insert(head.to_owned(), value);
        return;
    }
    let entry = root
        .entry(head.to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    if !entry.is_object() {
        *entry = Value::Object(Map::new());
    }
    if let Some(object) = entry.as_object_mut() {
        insert_nested(object, &tail[0], &tail[1..], value);
    }
}

fn bracket_segments(name: &str) -> Option<Vec<String>> {
    let mut segments = Vec::new();
    let mut rest = name;
    let end = rest.find('[')?;
    segments.push(rest[..end].to_owned());
    rest = &rest[end..];
    while !rest.is_empty() {
        let inner = rest.strip_prefix('[')?;
        let close = inner.find(']')?;
        segments.push(inner[..close].to_owned());
        rest = &inner[close + 1..];
    }
    Some(segments)
}

fn multipart_fields(bytes: &[u8], boundary: &str) -> Option<Vec<(String, String)>> {
    let parts = multipart_parts(bytes, boundary)?;
    Some(
        parts
            .into_iter()
            .filter(|part| part.name != "file")
            .map(|part| {
                (
                    part.name,
                    String::from_utf8_lossy(&part.content).into_owned(),
                )
            })
            .collect(),
    )
}

struct Part {
    name: String,
    filename: Option<String>,
    content: Vec<u8>,
}

fn multipart_parts(bytes: &[u8], boundary: &str) -> Option<Vec<Part>> {
    let delimiter = format!("--{boundary}");
    let delimiter = delimiter.as_bytes();
    let mut parts = Vec::new();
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
        let name = attr(headers, "name")?;
        parts.push(Part {
            name,
            filename: attr(headers, "filename"),
            content: bytes[body_start..body_end].to_vec(),
        });
        position = next + delimiter.len();
    }
    Some(parts)
}

fn parse_multipart(bytes: &[u8], boundary: &str) -> Option<Value> {
    let mut object = Map::new();
    for part in multipart_parts(bytes, boundary)? {
        if part.name == "file" {
            object.insert(
                "media".to_owned(),
                Value::String(base64::engine::general_purpose::STANDARD.encode(part.content)),
            );
            if let Some(file_name) = part.filename {
                object.insert("file_name".to_owned(), Value::String(file_name));
            }
        } else {
            object.insert(
                part.name,
                Value::String(String::from_utf8_lossy(&part.content).into_owned()),
            );
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    const BOUNDARY: &str = "evolution-sim-boundary";

    fn multipart_headers() -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(
            CONTENT_TYPE,
            HeaderValue::from_str(&format!("multipart/form-data; boundary={BOUNDARY}"))
                .expect("content type"),
        );
        headers
    }

    fn json_headers() -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        headers
    }

    fn multipart(fields: &[(&str, &str)]) -> Vec<u8> {
        let mut body = String::new();
        for (name, value) in fields {
            body.push_str(&format!("--{BOUNDARY}\r\n"));
            body.push_str(&format!(
                "Content-Disposition: form-data; name=\"{name}\"\r\n\r\n"
            ));
            body.push_str(value);
            body.push_str("\r\n");
        }
        body.push_str(&format!("--{BOUNDARY}--\r\n"));
        body.into_bytes()
    }

    #[test]
    fn multipart_rejects_quoted_as_json_text_with_500() {
        let fields = [
            ("number", "5511999990000"),
            (
                "quoted",
                "{\"key\":{\"id\":\"EXT-1\",\"remoteJid\":\"5511999990000@s.whatsapp.net\"}}",
            ),
        ];
        let outcome = simulate_send(&multipart_headers(), &multipart(&fields));
        assert_eq!(
            outcome,
            SendOutcome::Rejected {
                status: 500,
                reason: "the quoted field is JSON text in a multipart body",
            }
        );
        assert_eq!(outcome.status(), 500);
    }

    #[test]
    fn multipart_rejects_from_me_as_a_field_with_400() {
        for name in ["fromMe", "quoted[fromMe]", "quoted[key][fromMe]"] {
            let fields = [
                ("number", "5511999990000"),
                ("quoted[key][id]", "EXT-1"),
                ("quoted[key][remoteJid]", "5511999990000@s.whatsapp.net"),
                ("quoted[key][participant]", "5511999990000@s.whatsapp.net"),
                (name, "false"),
                ("quoted[message][conversation]", "hi"),
            ];
            let outcome = simulate_send(&multipart_headers(), &multipart(&fields));
            assert_eq!(
                outcome,
                SendOutcome::Rejected {
                    status: 400,
                    reason: "fromMe is not accepted as a field",
                },
                "{name}"
            );
        }
    }

    #[test]
    fn identifier_only_quote_is_accepted_without_a_quote() {
        let fields = [("number", "5511999990000"), ("quoted[key][id]", "EXT-1")];
        let outcome = simulate_send(&multipart_headers(), &multipart(&fields));
        assert_eq!(outcome, SendOutcome::WithoutQuote);
        assert_eq!(outcome.status(), 200);
        assert!(outcome.quoted().is_none());
    }

    #[test]
    fn complete_multipart_quote_is_accepted() {
        let fields = [
            ("number", "5511999990000"),
            ("quoted[key][id]", "EXT-1"),
            ("quoted[key][remoteJid]", "5511999990000@s.whatsapp.net"),
            ("quoted[key][participant]", "5511999990000@s.whatsapp.net"),
            ("quoted[message][conversation]", "the original"),
        ];
        let outcome = simulate_send(&multipart_headers(), &multipart(&fields));
        assert_eq!(
            outcome,
            SendOutcome::Quoted(serde_json::json!({
                "key": {
                    "id": "EXT-1",
                    "remoteJid": "5511999990000@s.whatsapp.net",
                    "participant": "5511999990000@s.whatsapp.net",
                },
                "message": {
                    "conversation": "the original",
                },
            }))
        );
    }

    #[test]
    fn json_without_quote_and_with_complete_quote() {
        let plain = serde_json::json!({
            "number": "5511999990000",
            "text": "hello",
        });
        let outcome = simulate_send(
            &json_headers(),
            serde_json::to_vec(&plain).expect("body").as_slice(),
        );
        assert_eq!(outcome, SendOutcome::WithoutQuote);

        let quoted = serde_json::json!({
            "key": {
                "id": "EXT-1",
                "remoteJid": "5511999990000@s.whatsapp.net",
                "participant": "5511999990000@s.whatsapp.net",
            },
            "message": {"conversation": "the original"},
        });
        let body = serde_json::json!({
            "number": "5511999990000",
            "text": "hello",
            "quoted": quoted,
        });
        let outcome = simulate_send(
            &json_headers(),
            serde_json::to_vec(&body).expect("body").as_slice(),
        );
        assert_eq!(outcome, SendOutcome::Quoted(quoted));

        let only_id = serde_json::json!({
            "number": "5511999990000",
            "text": "hello",
            "quoted": {"key": {"id": "EXT-1"}},
        });
        let outcome = simulate_send(
            &json_headers(),
            serde_json::to_vec(&only_id).expect("body").as_slice(),
        );
        assert_eq!(outcome, SendOutcome::WithoutQuote);
    }

    #[test]
    fn json_rejects_from_me_as_a_field_with_400() {
        let body = serde_json::json!({
            "number": "5511999990000",
            "text": "hello",
            "quoted": {
                "key": {
                    "id": "EXT-1",
                    "remoteJid": "5511999990000@s.whatsapp.net",
                    "participant": "5511999990000@s.whatsapp.net",
                    "fromMe": false,
                },
                "message": {"conversation": "the original"},
            },
        });
        let outcome = simulate_send(
            &json_headers(),
            serde_json::to_vec(&body).expect("body").as_slice(),
        );
        assert_eq!(
            outcome,
            SendOutcome::Rejected {
                status: 400,
                reason: "the quoted key carries fromMe",
            }
        );
    }
}
