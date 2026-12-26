use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use poph_evolution::{
    ChannelConfig, ConfigEvolution, DiskBlobs, EvolutionClient, EvolutionError, ReplyOutError,
    TransferError, WhatsAppEvolution, quoted_json, quoted_multipart_fields,
};
use poph_types::{
    Integration, IntegrationId, OutboundReply, ReplyKind, ReplyThumbnail, Secret, SendFile,
    SendText,
};
use serde_json::{Value, json};

const KEY: &str = "evolution-key-that-cannot-leak";
const EXTERNAL_ID: &str = "WAMID.QUOTED-1";
const DEST: &str = "5511999999999";
const CHAT_JID: &str = "5511999999999@s.whatsapp.net";
const AUTHOR: &str = "5511888888888@s.whatsapp.net";
const OWNER_PHONE: &str = "5511900000000";
const OWNER_JID: &str = "5511900000000@s.whatsapp.net";
const GROUP_JID: &str = "120363000000000000@g.us";
const THUMB: &str = "/9j/4AAQ";
const FILE_BYTES: &[u8] = b"%PDF-1.4 fake";
const FILE_NAME: &str = "manual.pdf";
const FILE_MIME: &str = "application/pdf";
const CAP: u64 = 1024 * 1024;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone)]
struct Script {
    code: u16,
    body: String,
}

fn ok(body: Value) -> Script {
    Script {
        code: 200,
        body: body.to_string(),
    }
}

fn sent_script() -> Script {
    ok(json!({"key": {"id": "SENT-1"}}))
}

fn owner_script() -> Script {
    ok(json!([{
        "instance": {
            "instanceName": "pop-atende",
            "ownerJid": format!("{OWNER_PHONE}@s.whatsapp.net"),
        }
    }]))
}

#[derive(Debug, Clone)]
struct ReceivedRequest {
    request_line: String,
    headers: BTreeMap<String, String>,
    raw_body: Vec<u8>,
}

impl ReceivedRequest {
    fn path(&self) -> &str {
        self.request_line
            .split_whitespace()
            .nth(1)
            .unwrap_or_default()
    }

    fn method(&self) -> &str {
        self.request_line
            .split_whitespace()
            .next()
            .unwrap_or_default()
    }

    fn raw_text(&self) -> String {
        String::from_utf8_lossy(&self.raw_body).into_owned()
    }

    fn body_json(&self) -> Value {
        serde_json::from_slice(&self.raw_body).unwrap_or(Value::Null)
    }

    fn boundary(&self) -> String {
        self.headers
            .get("content-type")
            .expect("multipart content type")
            .split("boundary=")
            .nth(1)
            .expect("multipart boundary")
            .trim()
            .to_owned()
    }
}

fn server(steps: Vec<Script>) -> (String, Arc<Mutex<Vec<ReceivedRequest>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("ephemeral port");
    let port = listener.local_addr().expect("local address").port();
    let received = Arc::new(Mutex::new(Vec::new()));
    let registration = Arc::clone(&received);
    std::thread::spawn(move || {
        for step in steps {
            let Ok((flow, _)) = listener.accept() else {
                return;
            };
            let captured = read_request(&flow);
            if let Ok(mut guard) = registration.lock() {
                guard.push(captured);
            }
            let _ = write_response(&flow, step.code, &step.body);
        }
    });
    (format!("http://127.0.0.1:{port}"), received)
}

fn read_request(flow: &TcpStream) -> ReceivedRequest {
    let mut reader = BufReader::new(flow);
    let mut request_line = String::new();
    let _ = reader.read_line(&mut request_line);
    let mut headers = BTreeMap::new();
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).unwrap_or(0) == 0 {
            break;
        }
        if header == "\r\n" || header == "\n" {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    let length: usize = headers
        .get("content-length")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; length];
    if length > 0 {
        let _ = reader.read_exact(&mut body);
    }
    ReceivedRequest {
        request_line: request_line.trim().to_owned(),
        headers,
        raw_body: body,
    }
}

fn write_response(flow: &TcpStream, code: u16, body: &str) -> std::io::Result<()> {
    let response = format!(
        "HTTP/1.1 {code} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let mut flow = flow;
    flow.write_all(response.as_bytes())?;
    flow.flush()
}

fn client(url: &str) -> EvolutionClient {
    EvolutionClient::new(
        ConfigEvolution::new(url, "pop-atende", Secret::new(KEY.to_owned()))
            .expect("valid configuration")
            .with_timeout(Duration::from_secs(5))
            .with_retry_delay(Duration::ZERO),
    )
    .expect("client")
}

fn channel(url: &str, root: &Path) -> WhatsAppEvolution {
    WhatsAppEvolution::new(
        client(url),
        ChannelConfig::new(
            IntegrationId::generate(),
            Secret::new("webhook-secret".to_owned()),
        )
        .expect("channel configuration"),
        Arc::new(DiskBlobs::new(root)),
    )
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "poph-evolution-reply-{tag}-{}-{}",
            std::process::id(),
            TEMP_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).expect("temp directory");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn write(&self, relative: &str, bytes: &[u8]) -> PathBuf {
        let path = self.path.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("parent directory");
        }
        std::fs::write(&path, bytes).expect("temp file");
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

struct Case {
    name: &'static str,
    reply: OutboundReply,
    message_json: &'static str,
    multipart_quoted: &'static [(&'static str, &'static str)],
}

fn reply(kind: ReplyKind) -> OutboundReply {
    OutboundReply {
        external_id: EXTERNAL_ID.to_owned(),
        chat_address: Some(CHAT_JID.to_owned()),
        from_account: false,
        author_address: Some(AUTHOR.to_owned()),
        author_name: Some("Ana".to_owned()),
        kind,
        text: None,
        duration_ms: None,
        file_name: None,
        mime: None,
        thumbnail: None,
    }
}

fn thumb() -> Option<ReplyThumbnail> {
    Some(ReplyThumbnail {
        mime: "image/jpeg".to_owned(),
        data: THUMB.to_owned(),
    })
}

fn cases() -> Vec<Case> {
    let mut text_reply = reply(ReplyKind::Text);
    text_reply.text = Some("the quoted text".to_owned());

    let mut image = reply(ReplyKind::Image);
    image.text = Some("a caption".to_owned());
    image.mime = Some("image/jpeg".to_owned());
    image.thumbnail = thumb();

    let mut video = reply(ReplyKind::Video);
    video.text = Some("watch this".to_owned());
    video.duration_ms = Some(123_400);
    video.mime = Some("video/mp4".to_owned());
    video.thumbnail = thumb();

    let mut gif = reply(ReplyKind::Gif);
    gif.duration_ms = Some(2_000);
    gif.mime = Some("image/gif".to_owned());
    gif.thumbnail = thumb();

    let mut voice = reply(ReplyKind::Voice);
    voice.duration_ms = Some(7_000);
    voice.mime = Some("audio/ogg; codecs=opus".to_owned());

    let mut audio = reply(ReplyKind::Audio);
    audio.duration_ms = Some(5_000);
    audio.mime = Some("audio/mpeg".to_owned());

    let mut document = reply(ReplyKind::Document);
    document.text = Some("manual".to_owned());
    document.file_name = Some(FILE_NAME.to_owned());
    document.mime = Some(FILE_MIME.to_owned());
    document.thumbnail = thumb();

    let mut sticker = reply(ReplyKind::Sticker);
    sticker.mime = Some("image/webp".to_owned());
    sticker.thumbnail = Some(ReplyThumbnail {
        mime: "image/png".to_owned(),
        data: THUMB.to_owned(),
    });

    let mut location = reply(ReplyKind::Location);
    location.text = Some("10 Flower Street".to_owned());

    vec![
        Case {
            name: "text",
            reply: text_reply,
            message_json: r#"{"conversation":"the quoted text"}"#,
            multipart_quoted: &[("quoted[message][conversation]", "the quoted text")],
        },
        Case {
            name: "image",
            reply: image,
            message_json: r#"{"imageMessage":{"caption":"a caption","jpegThumbnail":"/9j/4AAQ","mimetype":"image/jpeg"}}"#,
            multipart_quoted: &[
                ("quoted[message][imageMessage][caption]", "a caption"),
                ("quoted[message][imageMessage][mimetype]", "image/jpeg"),
                ("quoted[message][imageMessage][jpegThumbnail]", THUMB),
            ],
        },
        Case {
            name: "video",
            reply: video,
            message_json: r#"{"videoMessage":{"caption":"watch this","jpegThumbnail":"/9j/4AAQ","mimetype":"video/mp4","seconds":124}}"#,
            multipart_quoted: &[
                ("quoted[message][videoMessage][caption]", "watch this"),
                ("quoted[message][videoMessage][seconds]", "124"),
                ("quoted[message][videoMessage][mimetype]", "video/mp4"),
                ("quoted[message][videoMessage][jpegThumbnail]", THUMB),
            ],
        },
        Case {
            name: "gif",
            reply: gif,
            message_json: r#"{"videoMessage":{"gifPlayback":true,"jpegThumbnail":"/9j/4AAQ","mimetype":"image/gif","seconds":2}}"#,
            multipart_quoted: &[
                ("quoted[message][videoMessage][gifPlayback]", "true"),
                ("quoted[message][videoMessage][seconds]", "2"),
                ("quoted[message][videoMessage][mimetype]", "image/gif"),
                ("quoted[message][videoMessage][jpegThumbnail]", THUMB),
            ],
        },
        Case {
            name: "voice",
            reply: voice,
            message_json: r#"{"audioMessage":{"mimetype":"audio/ogg; codecs=opus","ptt":true,"seconds":7}}"#,
            multipart_quoted: &[
                ("quoted[message][audioMessage][ptt]", "true"),
                ("quoted[message][audioMessage][seconds]", "7"),
                (
                    "quoted[message][audioMessage][mimetype]",
                    "audio/ogg; codecs=opus",
                ),
            ],
        },
        Case {
            name: "audio",
            reply: audio,
            message_json: r#"{"audioMessage":{"mimetype":"audio/mpeg","seconds":5}}"#,
            multipart_quoted: &[
                ("quoted[message][audioMessage][seconds]", "5"),
                ("quoted[message][audioMessage][mimetype]", "audio/mpeg"),
            ],
        },
        Case {
            name: "document",
            reply: document,
            message_json: r#"{"documentMessage":{"caption":"manual","fileName":"manual.pdf","jpegThumbnail":"/9j/4AAQ","mimetype":"application/pdf"}}"#,
            multipart_quoted: &[
                ("quoted[message][documentMessage][caption]", "manual"),
                ("quoted[message][documentMessage][fileName]", FILE_NAME),
                ("quoted[message][documentMessage][mimetype]", FILE_MIME),
                ("quoted[message][documentMessage][jpegThumbnail]", THUMB),
            ],
        },
        Case {
            name: "sticker",
            reply: sticker,
            message_json: r#"{"stickerMessage":{"mimetype":"image/webp","pngThumbnail":"/9j/4AAQ"}}"#,
            multipart_quoted: &[
                ("quoted[message][stickerMessage][mimetype]", "image/webp"),
                ("quoted[message][stickerMessage][pngThumbnail]", THUMB),
            ],
        },
        Case {
            name: "location",
            reply: reply(ReplyKind::Location),
            message_json: r#"{"conversation":"Location"}"#,
            multipart_quoted: &[("quoted[message][conversation]", "Location")],
        },
        Case {
            name: "contact",
            reply: reply(ReplyKind::Contact),
            message_json: r#"{"conversation":"Contact"}"#,
            multipart_quoted: &[("quoted[message][conversation]", "Contact")],
        },
        Case {
            name: "poll",
            reply: reply(ReplyKind::Poll),
            message_json: r#"{"conversation":"Poll"}"#,
            multipart_quoted: &[("quoted[message][conversation]", "Poll")],
        },
        Case {
            name: "other",
            reply: reply(ReplyKind::Other),
            message_json: r#"{"conversation":"Unsupported message"}"#,
            multipart_quoted: &[("quoted[message][conversation]", "Unsupported message")],
        },
        Case {
            name: "location-summary",
            reply: location,
            message_json: r#"{"conversation":"10 Flower Street"}"#,
            multipart_quoted: &[("quoted[message][conversation]", "10 Flower Street")],
        },
    ]
}

fn expected_quoted_value(case: &Case) -> Value {
    let key = json!({
        "id": EXTERNAL_ID,
        "participant": AUTHOR,
        "remoteJid": CHAT_JID,
    });
    let message = if let Some((_, text)) = case
        .multipart_quoted
        .iter()
        .find(|(name, _)| *name == "quoted[message][conversation]")
    {
        let mut map = serde_json::Map::new();
        map.insert("conversation".to_owned(), Value::String((*text).to_owned()));
        Value::Object(map)
    } else {
        let mut kind = "";
        let mut fields = serde_json::Map::new();
        for (path, value) in case.multipart_quoted {
            let rest = path
                .strip_prefix("quoted[message][")
                .and_then(|rest| rest.strip_suffix(']'))
                .expect("quoted message path");
            let (name, field) = rest.split_once("][").expect("media field path");
            kind = name;
            let leaf = match field {
                "seconds" => Value::from(value.parse::<u64>().expect("seconds number")),
                "gifPlayback" | "ptt" => Value::Bool(*value == "true"),
                _ => Value::String((*value).to_owned()),
            };
            fields.insert(field.to_owned(), leaf);
        }
        let mut map = serde_json::Map::new();
        map.insert(kind.to_owned(), Value::Object(fields));
        Value::Object(map)
    };
    let mut quoted = serde_json::Map::new();
    quoted.insert("key".to_owned(), key);
    quoted.insert("message".to_owned(), message);
    Value::Object(quoted)
}

fn expected_text_body(case: &Case) -> String {
    let body = json!({
        "number": DEST,
        "text": "the answer",
        "quoted": expected_quoted_value(case),
    });
    serde_json::to_string(&body).expect("json")
}

fn expected_quoted_prefix(multipart_quoted: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut fields = vec![
        ("quoted[key][id]".to_owned(), EXTERNAL_ID.to_owned()),
        ("quoted[key][remoteJid]".to_owned(), CHAT_JID.to_owned()),
        ("quoted[key][participant]".to_owned(), AUTHOR.to_owned()),
    ];
    for (name, value) in multipart_quoted {
        fields.push(((*name).to_owned(), (*value).to_owned()));
    }
    fields
}

fn escape_filename(name: &str) -> String {
    name.chars()
        .filter(|character| !matches!(character, '\r' | '\n'))
        .collect::<String>()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

struct ExpectedFile<'a> {
    boundary: &'a str,
    media_type: &'a str,
    mime: &'a str,
    name: &'a str,
    caption: Option<&'a str>,
    bytes: &'a [u8],
    quoted: &'a [(String, String)],
}

fn expected_file_body(file: ExpectedFile<'_>) -> Vec<u8> {
    let mut head = String::new();
    let mut field = |name: &str, value: &str| {
        head.push_str(&format!(
            "--{}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n",
            file.boundary
        ));
    };
    field("number", DEST);
    field("mediatype", file.media_type);
    field("mimetype", file.mime);
    field("fileName", file.name);
    if let Some(caption) = file.caption {
        field("caption", caption);
    }
    for (name, value) in file.quoted {
        field(name, value);
    }
    head.push_str(&format!(
        "--{}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{}\"\r\nContent-Type: {}\r\n\r\n",
        file.boundary,
        escape_filename(file.name),
        file.mime
    ));
    let mut body = head.into_bytes();
    body.extend_from_slice(file.bytes);
    body.extend_from_slice(format!("\r\n--{}--\r\n", file.boundary).as_bytes());
    body
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn multipart_fields(body: &[u8], boundary: &str) -> (Vec<(String, String)>, Vec<u8>) {
    let marker = format!("--{boundary}");
    let marker = marker.as_bytes();
    let separator = b"\r\n\r\n";
    let mut fields = Vec::new();
    let mut file = Vec::new();
    let mut offset = 0usize;
    while let Some(relative) = find_bytes(&body[offset..], marker) {
        let start = offset + relative + marker.len();
        if body[start..].starts_with(b"--") {
            break;
        }
        let start = if body[start..].starts_with(b"\r\n") {
            start + 2
        } else {
            start
        };
        let Some(header_end) = find_bytes(&body[start..], separator) else {
            break;
        };
        let headers = String::from_utf8_lossy(&body[start..start + header_end]).into_owned();
        let value_start = start + header_end + separator.len();
        let next = find_bytes(&body[value_start..], marker)
            .map(|index| value_start + index)
            .unwrap_or(body.len());
        let mut value_end = next;
        if body[value_start..value_end].ends_with(b"\r\n") {
            value_end -= 2;
        }
        let value = &body[value_start..value_end];
        offset = next;
        let name = headers
            .split(';')
            .find_map(|part| part.trim().strip_prefix("name=\""))
            .and_then(|part| part.strip_suffix('"'));
        let Some(name) = name else {
            continue;
        };
        if headers.contains("filename=") || name == "file" {
            file = value.to_vec();
        } else {
            fields.push((
                name.to_owned(),
                String::from_utf8(value.to_vec()).expect("field is UTF-8"),
            ));
        }
    }
    (fields, file)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Complete,
    Rejected(u16),
    SilentNoQuote,
}

fn evolution_multipart_verdict(fields: &[(String, String)]) -> Verdict {
    let has_field = |wanted: &str| fields.iter().any(|(name, _)| name == wanted);
    if fields
        .iter()
        .any(|(name, value)| name == "quoted" && value.trim_start().starts_with('{'))
    {
        return Verdict::Rejected(500);
    }
    if fields.iter().any(|(name, _)| {
        name == "fromMe" || name == "quoted[fromMe]" || name == "quoted[key][fromMe]"
    }) {
        return Verdict::Rejected(400);
    }
    let has_key_id = has_field("quoted[key][id]");
    let has_message = fields
        .iter()
        .any(|(name, _)| name.starts_with("quoted[message]["));
    let has_remote_jid = has_field("quoted[key][remoteJid]");
    let has_participant = has_field("quoted[key][participant]");
    if !fields.iter().any(|(name, _)| name.starts_with("quoted[")) {
        return Verdict::SilentNoQuote;
    }
    if !has_key_id {
        return Verdict::Rejected(400);
    }
    if has_remote_jid && has_participant && has_message {
        Verdict::Complete
    } else if !has_message && !has_remote_jid && !has_participant {
        Verdict::SilentNoQuote
    } else {
        Verdict::Rejected(400)
    }
}

fn evolution_json_verdict(value: &Value) -> Verdict {
    let Some(quoted) = value.get("quoted") else {
        return Verdict::SilentNoQuote;
    };
    let Some(object) = quoted.as_object() else {
        return Verdict::SilentNoQuote;
    };
    if object
        .get("key")
        .and_then(|key| key.get("fromMe"))
        .is_some()
        || object.get("fromMe").is_some()
    {
        return Verdict::Rejected(400);
    }
    let key = object.get("key").and_then(Value::as_object);
    let Some(key) = key else {
        return Verdict::SilentNoQuote;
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
        Verdict::Complete
    } else if has_id {
        Verdict::SilentNoQuote
    } else {
        Verdict::Rejected(400)
    }
}

#[tokio::test]
async fn text_send_without_quote_is_byte_identical_to_today() {
    let (url, received) = server(vec![sent_script()]);
    let sent = client(&url)
        .send_text(DEST, "the answer")
        .await
        .expect("send");
    assert_eq!(sent.as_deref(), Some("SENT-1"));
    let requests = received.lock().unwrap();
    let request = &requests[0];
    assert_eq!(request.method(), "POST");
    assert_eq!(request.path(), "/message/sendText/pop-atende");
    assert_eq!(
        request.headers.get("content-type").map(String::as_str),
        Some("application/json")
    );
    assert_eq!(
        request.raw_text(),
        r#"{"number":"5511999999999","text":"the answer"}"#
    );
}

#[tokio::test]
async fn text_send_with_quote_matches_the_evolution_json_byte_for_byte() {
    for case in cases() {
        let (url, received) = server(vec![sent_script()]);
        let sent = client(&url)
            .send_text_with_reply(DEST, "the answer", Some(&case.reply))
            .await
            .unwrap_or_else(|error| panic!("{}: {error}", case.name));
        assert_eq!(sent.as_deref(), Some("SENT-1"), "{}", case.name);
        let requests = received.lock().unwrap();
        let request = &requests[0];
        assert_eq!(
            request.path(),
            "/message/sendText/pop-atende",
            "{}",
            case.name
        );
        let raw = request.raw_text();
        assert_eq!(raw, expected_text_body(&case), "{}", case.name);
        assert!(!raw.contains("fromMe"), "{}: {raw}", case.name);
        let body = request.body_json();
        assert_eq!(
            body["quoted"]["message"],
            serde_json::from_str::<Value>(case.message_json).expect("message fixture"),
            "{}",
            case.name
        );
        assert_eq!(body["quoted"]["key"]["id"], EXTERNAL_ID, "{}", case.name);
        assert_eq!(
            body["quoted"]["key"]["remoteJid"], CHAT_JID,
            "{}",
            case.name
        );
        assert_eq!(
            body["quoted"]["key"]["participant"], AUTHOR,
            "{}",
            case.name
        );
        assert_eq!(
            evolution_json_verdict(&body),
            Verdict::Complete,
            "{}",
            case.name
        );
    }
}

#[tokio::test]
async fn file_multipart_with_quote_matches_the_evolution_body_byte_for_byte() {
    for case in cases() {
        let dir = TempDir::new("multipart");
        let path = dir.write(FILE_NAME, FILE_BYTES);
        let (url, received) = server(vec![sent_script()]);
        let sent = client(&url)
            .send_media_file_with_quote(
                DEST,
                &path,
                FILE_MIME,
                FILE_NAME,
                Some("see the file"),
                CAP,
                Some(&case.reply),
            )
            .await
            .unwrap_or_else(|error| panic!("{}: {error}", case.name));
        assert_eq!(sent.as_deref(), Some("SENT-1"), "{}", case.name);
        let requests = received.lock().unwrap();
        let request = &requests[0];
        assert_eq!(
            request.path(),
            "/message/sendMedia/pop-atende",
            "{}",
            case.name
        );
        assert!(
            request
                .headers
                .get("content-type")
                .is_some_and(|value| value.starts_with("multipart/form-data; boundary=")),
            "{}",
            case.name
        );
        let boundary = request.boundary();
        let quoted = expected_quoted_prefix(case.multipart_quoted);
        let expected = expected_file_body(ExpectedFile {
            boundary: &boundary,
            media_type: "document",
            mime: FILE_MIME,
            name: FILE_NAME,
            caption: Some("see the file"),
            bytes: FILE_BYTES,
            quoted: &quoted,
        });
        assert_eq!(
            request
                .headers
                .get("content-length")
                .and_then(|value| value.parse::<usize>().ok()),
            Some(expected.len()),
            "{}",
            case.name
        );
        assert_eq!(request.raw_body, expected, "{}", case.name);
        let raw = request.raw_text();
        assert!(!raw.contains("fromMe"), "{}: {raw}", case.name);
        assert!(!raw.contains("name=\"quoted\""), "{}: {raw}", case.name);
        let (fields, file) = multipart_fields(&request.raw_body, &boundary);
        assert_eq!(file, FILE_BYTES, "{}", case.name);
        assert_eq!(
            evolution_multipart_verdict(&fields),
            Verdict::Complete,
            "{}: {fields:?}",
            case.name
        );
        let mut expected_fields = vec![
            ("quoted[key][id]".to_owned(), EXTERNAL_ID.to_owned()),
            ("quoted[key][remoteJid]".to_owned(), CHAT_JID.to_owned()),
            ("quoted[key][participant]".to_owned(), AUTHOR.to_owned()),
        ];
        for (name, value) in case.multipart_quoted {
            expected_fields.push(((*name).to_owned(), (*value).to_owned()));
        }
        for (name, value) in expected_fields {
            assert!(
                fields.contains(&(name.clone(), value.clone())),
                "{}: missing {name}={value:?} in {fields:?}",
                case.name
            );
        }
    }
}

#[tokio::test]
async fn file_name_with_quotes_accent_and_newline_survives_in_field_and_quote() {
    let name = "Ren\u{e9}e \"final\"\nline.pdf";
    let dir = TempDir::new("filename");
    let path = dir.write("document.pdf", FILE_BYTES);
    let mut document = reply(ReplyKind::Document);
    document.text = Some("quoted caption".to_owned());
    document.file_name = Some(name.to_owned());
    document.mime = Some(FILE_MIME.to_owned());
    let (url, received) = server(vec![sent_script()]);
    client(&url)
        .send_media_file_with_quote(
            DEST,
            &path,
            FILE_MIME,
            name,
            Some("attached"),
            CAP,
            Some(&document),
        )
        .await
        .expect("send");
    let requests = received.lock().unwrap();
    let request = &requests[0];
    let boundary = request.boundary();
    let quoted: Vec<(String, String)> = vec![
        ("quoted[key][id]".to_owned(), EXTERNAL_ID.to_owned()),
        ("quoted[key][remoteJid]".to_owned(), CHAT_JID.to_owned()),
        ("quoted[key][participant]".to_owned(), AUTHOR.to_owned()),
        (
            "quoted[message][documentMessage][caption]".to_owned(),
            "quoted caption".to_owned(),
        ),
        (
            "quoted[message][documentMessage][fileName]".to_owned(),
            name.to_owned(),
        ),
        (
            "quoted[message][documentMessage][mimetype]".to_owned(),
            FILE_MIME.to_owned(),
        ),
    ];
    let expected = expected_file_body(ExpectedFile {
        boundary: &boundary,
        media_type: "document",
        mime: FILE_MIME,
        name,
        caption: Some("attached"),
        bytes: FILE_BYTES,
        quoted: &quoted,
    });
    assert_eq!(request.raw_body, expected);
    let raw = request.raw_text();
    assert!(raw.contains(&format!("name=\"fileName\"\r\n\r\n{name}\r\n")));
    assert!(raw.contains(&format!(
        "name=\"quoted[message][documentMessage][fileName]\"\r\n\r\n{name}\r\n"
    )));
    let header_name = escape_filename(name);
    assert!(raw.contains(&format!("name=\"file\"; filename=\"{header_name}\"")));
    assert!(!raw.contains(&format!("filename=\"{name}\"")));
}

#[tokio::test]
async fn filename_quotes_accent_and_newline_are_json_escaped_in_the_quote() {
    let name = "Ren\u{e9}e \"final\"\nline.pdf";
    let mut document = reply(ReplyKind::Document);
    document.file_name = Some(name.to_owned());
    document.mime = Some(FILE_MIME.to_owned());
    let (url, received) = server(vec![sent_script()]);
    client(&url)
        .send_text_with_reply(DEST, "the answer", Some(&document))
        .await
        .expect("send");
    let requests = received.lock().unwrap();
    let raw = requests[0].raw_text();
    let body = requests[0].body_json();
    assert_eq!(
        body["quoted"]["message"]["documentMessage"]["fileName"],
        name
    );
    assert!(raw.contains(r#"\"final\""#));
    assert!(raw.contains(r#"\nline.pdf"#));
    assert!(!raw.contains('\n'));
}

#[test]
fn addresses_are_normalized_and_remote_jid_falls_back_to_the_destination() {
    let mut fallback = reply(ReplyKind::Text);
    fallback.text = Some("the quoted text".to_owned());
    fallback.chat_address = None;
    fallback.author_address = Some("5511888888888".to_owned());
    let quoted = quoted_json(&fallback, DEST, None).expect("quoted");
    assert_eq!(quoted["key"]["id"], EXTERNAL_ID);
    assert_eq!(quoted["key"]["remoteJid"], "5511999999999@s.whatsapp.net");
    assert_eq!(quoted["key"]["participant"], "5511888888888@s.whatsapp.net");
    assert!(quoted["key"].get("fromMe").is_none());

    let mut contact = reply(ReplyKind::Text);
    contact.chat_address = Some("5511777777777@s.whatsapp.net".to_owned());
    contact.author_address = None;
    let quoted = quoted_json(&contact, DEST, None).expect("quoted");
    assert_eq!(quoted["key"]["remoteJid"], "5511777777777@s.whatsapp.net");
    assert_eq!(quoted["key"]["participant"], "5511777777777@s.whatsapp.net");

    let mut group = reply(ReplyKind::Text);
    group.chat_address = Some(GROUP_JID.to_owned());
    group.author_address = Some("5511888888888@lid".to_owned());
    let quoted = quoted_json(&group, GROUP_JID, None).expect("quoted");
    assert_eq!(quoted["key"]["remoteJid"], GROUP_JID);
    assert_eq!(quoted["key"]["participant"], "5511888888888@lid");

    let mut direct = reply(ReplyKind::Text);
    direct.chat_address = None;
    direct.author_address = Some(AUTHOR.to_owned());
    let quoted = quoted_json(&direct, DEST, None).expect("quoted");
    assert_eq!(quoted["key"]["remoteJid"], "5511999999999@s.whatsapp.net");

    let mut group_fallback = reply(ReplyKind::Text);
    group_fallback.chat_address = None;
    group_fallback.author_address = Some("5511888888888@s.whatsapp.net".to_owned());
    let quoted = quoted_json(&group_fallback, GROUP_JID, None).expect("quoted");
    assert_eq!(quoted["key"]["remoteJid"], GROUP_JID);
    assert_eq!(quoted["key"]["participant"], "5511888888888@s.whatsapp.net");
}

#[tokio::test]
async fn own_line_quote_uses_the_owner_phone_in_json_and_multipart() {
    let mut own = reply(ReplyKind::Text);
    own.from_account = true;
    own.text = Some("sent from the phone".to_owned());
    own.author_address = Some(AUTHOR.to_owned());
    let (url, received) = server(vec![owner_script(), sent_script()]);
    client(&url)
        .send_text_with_reply(DEST, "the answer", Some(&own))
        .await
        .expect("send");
    {
        let requests = received.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].method(), "GET");
        assert_eq!(
            requests[0].path(),
            "/instance/fetchInstances?instanceName=pop-atende"
        );
        assert_eq!(requests[1].method(), "POST");
        assert_eq!(requests[1].path(), "/message/sendText/pop-atende");
        let body = requests[1].body_json();
        assert_eq!(body["quoted"]["key"]["participant"], OWNER_JID);
        assert_eq!(evolution_json_verdict(&body), Verdict::Complete);
    }

    let dir = TempDir::new("own-line");
    let path = dir.write(FILE_NAME, FILE_BYTES);
    let mut own_document = reply(ReplyKind::Document);
    own_document.from_account = true;
    own_document.file_name = Some(FILE_NAME.to_owned());
    own_document.mime = Some(FILE_MIME.to_owned());
    let (url, received) = server(vec![owner_script(), sent_script()]);
    client(&url)
        .send_media_file_with_quote(
            DEST,
            &path,
            FILE_MIME,
            FILE_NAME,
            None,
            CAP,
            Some(&own_document),
        )
        .await
        .expect("send");
    let requests = received.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(
        requests[0].path(),
        "/instance/fetchInstances?instanceName=pop-atende"
    );
    let boundary = requests[1].boundary();
    let (fields, _file) = multipart_fields(&requests[1].raw_body, &boundary);
    assert!(
        fields.contains(&("quoted[key][participant]".to_owned(), OWNER_JID.to_owned())),
        "{fields:?}"
    );
    assert_eq!(evolution_multipart_verdict(&fields), Verdict::Complete);
}

#[tokio::test]
async fn own_line_quote_without_owner_phone_fails_transiently_without_sending() {
    let mut own = reply(ReplyKind::Text);
    own.from_account = true;
    own.text = Some("sent from the phone".to_owned());
    let (url, received) = server(vec![ok(json!([]))]);
    let error = client(&url)
        .send_text_with_reply(DEST, "the answer", Some(&own))
        .await
        .expect_err("owner phone unavailable");
    assert!(matches!(error, EvolutionError::Network(_)), "{error:?}");
    assert!(error.is_transient());
    {
        let requests = received.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(
            requests[0].path(),
            "/instance/fetchInstances?instanceName=pop-atende"
        );
    }

    let dir = TempDir::new("own-missing");
    let path = dir.write(FILE_NAME, FILE_BYTES);
    let mut own_document = reply(ReplyKind::Document);
    own_document.from_account = true;
    let (url, received) = server(vec![ok(json!([]))]);
    let error = client(&url)
        .send_media_file_with_quote(
            DEST,
            &path,
            FILE_MIME,
            FILE_NAME,
            None,
            CAP,
            Some(&own_document),
        )
        .await
        .expect_err("owner phone unavailable");
    assert!(
        matches!(&error, TransferError::Evolution(EvolutionError::Network(_))),
        "{error:?}"
    );
    assert!(error.is_transient());
    let requests = received.lock().unwrap();
    assert_eq!(requests.len(), 1);
}

#[tokio::test]
async fn group_without_known_participant_builds_no_citation() {
    let mut group = reply(ReplyKind::Text);
    group.chat_address = Some(GROUP_JID.to_owned());
    group.author_address = None;
    assert_eq!(
        quoted_json(&group, GROUP_JID, None),
        Err(ReplyOutError::ParticipantUnavailable)
    );
    assert_eq!(
        quoted_multipart_fields(&group, GROUP_JID, None),
        Err(ReplyOutError::ParticipantUnavailable)
    );
    let (url, received) = server(vec![]);
    let error = client(&url)
        .send_text_with_reply(GROUP_JID, "the answer", Some(&group))
        .await
        .expect_err("group without participant");
    assert!(
        matches!(error, EvolutionError::InvalidConfiguration(_)),
        "{error:?}"
    );
    assert!(!error.is_transient());
    assert!(received.lock().unwrap().is_empty());

    let dir = TempDir::new("group-missing");
    let path = dir.write(FILE_NAME, FILE_BYTES);
    let (url, received) = server(vec![]);
    let error = client(&url)
        .send_media_file_with_quote(
            GROUP_JID,
            &path,
            FILE_MIME,
            FILE_NAME,
            None,
            CAP,
            Some(&group),
        )
        .await
        .expect_err("group without participant");
    assert!(
        matches!(
            &error,
            TransferError::Evolution(EvolutionError::InvalidConfiguration(_))
        ),
        "{error:?}"
    );
    assert!(received.lock().unwrap().is_empty());
}

#[test]
fn writer_refuses_incomplete_reply_inputs() {
    let mut empty_id = reply(ReplyKind::Text);
    empty_id.external_id = "   ".to_owned();
    assert_eq!(
        quoted_json(&empty_id, DEST, None),
        Err(ReplyOutError::MissingIdentifier)
    );
    let mut no_address = reply(ReplyKind::Text);
    no_address.chat_address = None;
    assert_eq!(
        quoted_json(&no_address, "   ", None),
        Err(ReplyOutError::MissingAddress)
    );
}

#[test]
fn bad_formats_and_identifier_only_quote_are_rejected_by_the_evolution_rules() {
    let only_id_fields = vec![
        ("number".to_owned(), DEST.to_owned()),
        ("quoted[key][id]".to_owned(), EXTERNAL_ID.to_owned()),
    ];
    assert_eq!(
        evolution_multipart_verdict(&only_id_fields),
        Verdict::SilentNoQuote
    );
    let json_as_text_fields = vec![
        ("number".to_owned(), DEST.to_owned()),
        (
            "quoted".to_owned(),
            json!({"key": {"id": EXTERNAL_ID}}).to_string(),
        ),
    ];
    assert_eq!(
        evolution_multipart_verdict(&json_as_text_fields),
        Verdict::Rejected(500)
    );
    let from_me_fields = vec![
        ("number".to_owned(), DEST.to_owned()),
        ("quoted[key][id]".to_owned(), EXTERNAL_ID.to_owned()),
        ("quoted[key][remoteJid]".to_owned(), CHAT_JID.to_owned()),
        ("quoted[key][participant]".to_owned(), AUTHOR.to_owned()),
        ("quoted[key][fromMe]".to_owned(), "false".to_owned()),
        ("quoted[message][conversation]".to_owned(), "hi".to_owned()),
    ];
    assert_eq!(
        evolution_multipart_verdict(&from_me_fields),
        Verdict::Rejected(400)
    );

    let reply = cases()
        .into_iter()
        .find(|case| case.name == "document")
        .expect("document case")
        .reply;
    let generated = quoted_multipart_fields(&reply, DEST, None).expect("fields");
    assert_eq!(evolution_multipart_verdict(&generated), Verdict::Complete);
    assert!(generated.iter().all(|(name, _)| name != "quoted"));
    assert!(
        generated
            .iter()
            .all(|(name, _)| !name.to_ascii_lowercase().contains("fromme"))
    );
    let raw = generated
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!raw.contains("fromMe"));
    assert!(!raw.contains("\"quoted\":"));

    let only_id_json = json!({"quoted": {"key": {"id": EXTERNAL_ID}}});
    assert_eq!(
        evolution_json_verdict(&only_id_json),
        Verdict::SilentNoQuote
    );
    let from_me_json = json!({
        "quoted": {
            "key": {"id": EXTERNAL_ID, "remoteJid": CHAT_JID, "participant": AUTHOR, "fromMe": false},
            "message": {"conversation": "hi"}
        }
    });
    assert_eq!(
        evolution_json_verdict(&from_me_json),
        Verdict::Rejected(400)
    );
    let generated = quoted_json(&reply, DEST, None).expect("json");
    assert_eq!(
        evolution_json_verdict(&json!({"quoted": generated})),
        Verdict::Complete
    );
    assert!(generated["key"].get("fromMe").is_none());
    assert!(generated["key"].get("id").is_some());
    assert!(generated["key"].get("remoteJid").is_some());
    assert!(generated["key"].get("participant").is_some());
    assert!(generated.get("message").is_some());
}

#[tokio::test]
async fn file_send_without_quote_is_byte_identical_to_today() {
    let dir = TempDir::new("plain-file");
    let path = dir.write(FILE_NAME, FILE_BYTES);
    let (url, received) = server(vec![sent_script()]);
    client(&url)
        .send_media_file_with_cap(DEST, &path, FILE_MIME, FILE_NAME, Some("hello"), CAP)
        .await
        .expect("send");
    {
        let requests = received.lock().unwrap();
        let request = &requests[0];
        let boundary = request.boundary();
        let expected = expected_file_body(ExpectedFile {
            boundary: &boundary,
            media_type: "document",
            mime: FILE_MIME,
            name: FILE_NAME,
            caption: Some("hello"),
            bytes: FILE_BYTES,
            quoted: &[],
        });
        assert_eq!(request.raw_body, expected);
        let raw = request.raw_text();
        assert!(!raw.contains("quoted"));
        assert!(!raw.contains("fromMe"));
    }

    let (url, received) = server(vec![sent_script()]);
    client(&url)
        .send_attachment_with_cap(DEST, b"PDF", FILE_MIME, "a.pdf", None, CAP)
        .await
        .expect("send");
    let requests = received.lock().unwrap();
    let request = &requests[0];
    let expected = json!({
        "number": DEST,
        "mediatype": "document",
        "mimetype": FILE_MIME,
        "fileName": "a.pdf",
        "media": "UERG",
    });
    assert_eq!(
        request.raw_text(),
        serde_json::to_string(&expected).expect("json")
    );
}

#[tokio::test]
async fn base64_attachment_with_quote_uses_the_json_quoted_object() {
    let mut document = reply(ReplyKind::Document);
    document.file_name = Some(FILE_NAME.to_owned());
    document.text = Some("manual".to_owned());
    document.mime = Some(FILE_MIME.to_owned());
    let (url, received) = server(vec![sent_script()]);
    client(&url)
        .send_attachment_with_reply(
            DEST,
            b"PDF",
            FILE_MIME,
            FILE_NAME,
            Some("same file"),
            CAP,
            Some(&document),
        )
        .await
        .expect("send");
    let requests = received.lock().unwrap();
    let request = &requests[0];
    let raw = request.raw_text();
    let expected = json!({
        "number": DEST,
        "mediatype": "document",
        "mimetype": FILE_MIME,
        "fileName": FILE_NAME,
        "media": "UERG",
        "caption": "same file",
        "quoted": {
            "key": {
                "id": EXTERNAL_ID,
                "participant": AUTHOR,
                "remoteJid": CHAT_JID,
            },
            "message": {
                "documentMessage": {
                    "caption": "manual",
                    "fileName": FILE_NAME,
                    "mimetype": FILE_MIME,
                },
            },
        },
    });
    assert_eq!(raw, serde_json::to_string(&expected).expect("json"));
    let body = request.body_json();
    assert_eq!(body, expected);
    assert_eq!(evolution_json_verdict(&body), Verdict::Complete);
    assert!(!raw.contains("fromMe"));
}

#[tokio::test]
async fn multipart_outgoing_media_types_with_quote_match_bytes() {
    let mut quoted_image = reply(ReplyKind::Image);
    quoted_image.text = Some("already sent".to_owned());
    quoted_image.mime = Some("image/jpeg".to_owned());
    quoted_image.thumbnail = thumb();
    let quoted = expected_quoted_prefix(&[
        ("quoted[message][imageMessage][caption]", "already sent"),
        ("quoted[message][imageMessage][mimetype]", "image/jpeg"),
        ("quoted[message][imageMessage][jpegThumbnail]", THUMB),
    ]);
    let cases: [(&str, &str, &[u8], &str, &str); 6] = [
        (
            "image/png",
            "photo.png",
            b"\x89PNG fake",
            "image",
            "caption one",
        ),
        (
            "video/mp4",
            "clip.mp4",
            b"MP4 fake",
            "document",
            "caption two",
        ),
        (
            "audio/mpeg",
            "song.mp3",
            b"ID3 fake",
            "audio",
            "caption three",
        ),
        (
            "audio/ogg; codecs=opus",
            "voice.ogg",
            b"OggS fake",
            "audio",
            "caption four",
        ),
        (
            "application/pdf",
            "manual.pdf",
            b"%PDF fake",
            "document",
            "caption five",
        ),
        (
            "image/webp",
            "sticker.webp",
            b"RIFF fake",
            "image",
            "caption six",
        ),
    ];
    for (mime, name, bytes, media_type, caption) in cases {
        let dir = TempDir::new("outgoing");
        let path = dir.write("source.bin", bytes);
        let (url, received) = server(vec![sent_script()]);
        client(&url)
            .send_media_file_with_quote(
                DEST,
                &path,
                mime,
                name,
                Some(caption),
                CAP,
                Some(&quoted_image),
            )
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let requests = received.lock().unwrap();
        let request = &requests[0];
        assert_eq!(request.path(), "/message/sendMedia/pop-atende", "{name}");
        let boundary = request.boundary();
        let expected = expected_file_body(ExpectedFile {
            boundary: &boundary,
            media_type,
            mime,
            name,
            caption: Some(caption),
            bytes,
            quoted: &quoted,
        });
        assert_eq!(request.raw_body, expected, "{name}");
        let raw = request.raw_text();
        assert!(!raw.contains("fromMe"), "{name}: {raw}");
        assert!(!raw.contains("name=\"quoted\""), "{name}: {raw}");
        let (fields, file) = multipart_fields(&request.raw_body, &boundary);
        assert_eq!(file, bytes, "{name}");
        assert_eq!(
            evolution_multipart_verdict(&fields),
            Verdict::Complete,
            "{name}"
        );
    }
}

#[tokio::test]
async fn integration_sends_text_and_files_with_quote_while_capability_stays_false() {
    let dir = TempDir::new("integration");
    let _ = dir.write("doc.pdf", FILE_BYTES);
    let (url, received) = server(vec![
        sent_script(),
        sent_script(),
        sent_script(),
        sent_script(),
        sent_script(),
    ]);
    let channel = channel(&url, dir.path());
    let manifest = channel.manifest().expect("manifest");
    assert!(!manifest.capabilities.reply);

    let mut text_reply = reply(ReplyKind::Text);
    text_reply.text = Some("the quoted text".to_owned());
    let text_command = SendText {
        idempotency: "t:0".to_owned(),
        peer: DEST.to_owned(),
        text: "the answer".to_owned(),
        reply: Some(text_reply.clone()),
    };
    assert_eq!(
        channel.send_text_receipt(text_command).await.expect("text"),
        Some("SENT-1".to_owned())
    );

    let file_command = SendFile {
        idempotency: "t:1".to_owned(),
        peer: DEST.to_owned(),
        name: FILE_NAME.to_owned(),
        mime: FILE_MIME.to_owned(),
        size_bytes: FILE_BYTES.len() as u64,
        sha256: "a".repeat(64),
        blob_ref: "doc.pdf".to_owned(),
        caption: Some("the file".to_owned()),
        reply: Some(text_reply),
    };
    assert_eq!(
        channel
            .send_file_receipt(file_command.clone())
            .await
            .expect("file"),
        Some("SENT-1".to_owned())
    );
    assert_eq!(
        channel
            .send_file_multipart(file_command)
            .await
            .expect("multipart"),
        Some("SENT-1".to_owned())
    );

    let plain_text = SendText {
        idempotency: "t:2".to_owned(),
        peer: DEST.to_owned(),
        text: "the answer".to_owned(),
        reply: None,
    };
    assert_eq!(
        channel
            .send_text_receipt(plain_text)
            .await
            .expect("plain text"),
        Some("SENT-1".to_owned())
    );
    let plain_file = SendFile {
        idempotency: "t:3".to_owned(),
        peer: DEST.to_owned(),
        name: FILE_NAME.to_owned(),
        mime: FILE_MIME.to_owned(),
        size_bytes: FILE_BYTES.len() as u64,
        sha256: "a".repeat(64),
        blob_ref: "doc.pdf".to_owned(),
        caption: Some("the file".to_owned()),
        reply: None,
    };
    assert_eq!(
        channel
            .send_file_receipt(plain_file)
            .await
            .expect("plain file"),
        Some("SENT-1".to_owned())
    );

    let requests = received.lock().unwrap();
    assert_eq!(requests.len(), 5);
    let text_body = requests[0].body_json();
    assert_eq!(evolution_json_verdict(&text_body), Verdict::Complete);
    let file_body = requests[1].body_json();
    assert_eq!(evolution_json_verdict(&file_body), Verdict::Complete);
    assert_eq!(file_body["caption"], "the file");
    let boundary = requests[2].boundary();
    let (fields, file) = multipart_fields(&requests[2].raw_body, &boundary);
    assert_eq!(file, FILE_BYTES);
    assert_eq!(evolution_multipart_verdict(&fields), Verdict::Complete);
    assert!(fields.contains(&("quoted[key][id]".to_owned(), EXTERNAL_ID.to_owned())));
    assert_eq!(
        requests[3].raw_text(),
        r#"{"number":"5511999999999","text":"the answer"}"#
    );
    let expected_plain_file = json!({
        "number": DEST,
        "mediatype": "document",
        "mimetype": FILE_MIME,
        "fileName": FILE_NAME,
        "media": "JVBERi0xLjQgZmFrZQ==",
        "caption": "the file",
    });
    assert_eq!(
        requests[4].raw_text(),
        serde_json::to_string(&expected_plain_file).expect("json")
    );
}
