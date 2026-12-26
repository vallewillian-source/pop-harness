use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use poph_evolution::{
    ATTACHMENT_CAP, AttachmentSource, ChannelConfig, ConfigEvolution, DiskBlobs, EvolutionClient,
    EvolutionError, ReactionKey, WhatsAppEvolution, check_secret, interpret,
};
use poph_types::{
    EventSink, Integration, IntegrationError, IntegrationEvent, IntegrationId, IntegrationState,
    OutboundCommand, Presence, Secret, SendFile, SendText, SetPresence,
};
use serde_json::{Value, json};

const KEY: &str = "evolution-key-that-cannot-leak";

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

fn error(code: u16, message: &str) -> Script {
    Script {
        code,
        body: json!({"message": message}).to_string(),
    }
}

fn evolution_failure(message: &str) -> Script {
    Script {
        code: 400,
        body: json!({
            "status": 400,
            "error": "Bad Request",
            "response": {"message": [message]},
        })
        .to_string(),
    }
}

fn evolution_media_failure() -> Script {
    evolution_failure("TypeError: fetch failed")
}

#[derive(Debug, Clone)]
struct ReceivedRequest {
    request_line: String,
    headers: BTreeMap<String, String>,
    body: String,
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

    fn body_json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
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

fn slow_server(limit: usize) -> (String, Arc<Mutex<Vec<ReceivedRequest>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("ephemeral port");
    let port = listener.local_addr().expect("local address").port();
    let received = Arc::new(Mutex::new(Vec::new()));
    let registration = Arc::clone(&received);
    std::thread::spawn(move || {
        for _ in 0..limit {
            let Ok((flow, _)) = listener.accept() else {
                return;
            };
            let registration = Arc::clone(&registration);
            std::thread::spawn(move || {
                let captured = read_request(&flow);
                if let Ok(mut guard) = registration.lock() {
                    guard.push(captured);
                }
                std::thread::sleep(Duration::from_millis(250));
                let _ = write_response(&flow, 200, r#"{"base64": "aGk="}"#);
            });
        }
    });
    (format!("http://127.0.0.1:{port}"), received)
}

fn encoded(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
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
        body: String::from_utf8_lossy(&body).into_owned(),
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

fn channel(url: &str) -> WhatsAppEvolution {
    WhatsAppEvolution::new(
        client(url),
        ChannelConfig::new(
            IntegrationId::generate(),
            Secret::new("webhook-secret".to_owned()),
        )
        .expect("channel configuration"),
        Arc::new(DiskBlobs::new("/tmp/poph-evolution-tests-without-blobs")),
    )
}

#[tokio::test]
async fn text_goes_out_in_the_whatsapp_format_with_the_key_in_the_header() {
    let (url, received) = server(vec![ok(json!({"key": {"id": "ID-1"}}))]);
    let sent_id = client(&url)
        .send_text("5511999999999", "**bold** and _italic_")
        .await
        .expect("send");
    assert_eq!(sent_id.as_deref(), Some("ID-1"));

    let requests = received.lock().unwrap();
    let request = &requests[0];
    assert_eq!(request.method(), "POST");
    assert_eq!(request.path(), "/message/sendText/pop-atende");
    assert_eq!(request.headers.get("apikey").map(String::as_str), Some(KEY));
    let body = request.body_json();
    assert_eq!(body["number"], "5511999999999");
    assert_eq!(body["text"], "*bold* and _italic_");
}

#[tokio::test]
async fn long_text_goes_out_cut_at_the_channel_limit() {
    let (url, received) = server(vec![ok(json!({}))]);
    let long_text = "word ".repeat(1000);
    client(&url)
        .send_text("5511999999999", &long_text)
        .await
        .expect("send");
    let requests = received.lock().unwrap();
    let text = requests[0].body_json()["text"]
        .as_str()
        .expect("text")
        .to_owned();
    assert_eq!(text.chars().count(), poph_evolution::TEXT_LIMIT);
    assert!(text.ends_with('…'));
}

#[tokio::test]
async fn text_send_is_not_retried_on_500() {
    let (url, received) = server(vec![
        error(500, "instability"),
        ok(json!({"key": {"id": "ID-2"}})),
    ]);
    let error = client(&url)
        .send_text("5511999999999", "hi")
        .await
        .expect_err("a 500 on the send cannot be repeated");
    assert!(matches!(
        error,
        EvolutionError::Response { status: 500, .. }
    ));
    assert_eq!(received.lock().unwrap().len(), 1, "the send was repeated");
}

#[tokio::test]
async fn file_send_is_not_retried_on_503() {
    let (url, received) = server(vec![
        error(503, "unavailable"),
        ok(json!({"key": {"id": "ID-4"}})),
    ]);
    client(&url)
        .send_attachment("5511999999999", b"pdf", "application/pdf", "a.pdf", None)
        .await
        .expect_err("a 503 on the file send cannot be repeated");
    assert_eq!(received.lock().unwrap().len(), 1, "the file was sent twice");
}

#[tokio::test]
async fn presence_is_not_retried_and_attachment_download_retries_within_bound() {
    let (url, received) = server(vec![
        error(500, "instability"),
        ok(json!({"base64": "aGk="})),
    ]);
    client(&url)
        .send_presence("5511999999999", true)
        .await
        .expect_err("presence is not repeated");
    assert_eq!(received.lock().unwrap().len(), 1);

    let (url, received) = server(vec![
        error(500, "instability"),
        ok(json!({"base64": "aGk="})),
    ]);
    let data = json!({"key": {"id": "MSG-9"}, "message": {}});
    client(&url)
        .download_attachment("MSG-9", &data, ATTACHMENT_CAP)
        .await
        .expect("the download is retried once");
    assert_eq!(received.lock().unwrap().len(), 2);

    let (url, received) = server(vec![
        error(500, "instability"),
        error(500, "instability"),
        error(500, "instability"),
        ok(json!({"base64": "aGk="})),
    ]);
    let error = client(&url)
        .download_attachment("MSG-9", &data, ATTACHMENT_CAP)
        .await
        .expect_err("the download retries only the configured bound");
    assert!(matches!(
        error,
        EvolutionError::Response { status: 500, .. }
    ));
    assert_eq!(
        received.lock().unwrap().len(),
        poph_evolution::client::MEDIA_DOWNLOAD_RETRIES as usize + 1
    );
}

#[tokio::test]
async fn read_is_retried_once_on_500() {
    let (url, received) = server(vec![
        error(500, "instability"),
        ok(json!({"instance": {"state": "open"}})),
    ]);
    let state = client(&url)
        .connection_state()
        .await
        .expect("read repeated successfully");
    assert_eq!(state, "open");
    assert_eq!(received.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn counters_count_calls_and_failures() {
    let registration = poph_types::Registry::new();
    let metrics = poph_types::BaseMetrics::register(&registration).expect("registry");
    let (url, _) = server(vec![
        ok(json!({"key": {"id": "ID-5"}})),
        error(400, "invalid number"),
    ]);
    let client = EvolutionClient::new(
        ConfigEvolution::new(&url, "pop-atende", Secret::new(KEY.to_owned()))
            .expect("configuration")
            .with_metrics(metrics.clone()),
    )
    .expect("client");
    client
        .send_text("5511999999999", "hi")
        .await
        .expect("happy path");
    assert_eq!(metrics.evolution_calls.value(), 1);
    assert_eq!(metrics.evolution_errors.value(), 0);

    client
        .send_text("5511999999999", "hi")
        .await
        .expect_err("400");
    assert_eq!(metrics.evolution_calls.value(), 2);
    assert_eq!(metrics.evolution_errors.value(), 1);
}

#[tokio::test]
async fn provider_error_carries_no_number_jid_or_key() {
    let (url, _) = server(vec![error(
        400,
        &format!("Number 5511999998888@s.whatsapp.net is not registered for {KEY}"),
    )]);
    let error = client(&url)
        .send_text("5511999998888", "oi")
        .await
        .expect_err("400");
    let text = format!("{error} {error:?}");
    assert!(!text.contains("5511999998888"), "number leaked: {text}");
    assert!(!text.contains("whatsapp.net"), "JID leaked: {text}");
    assert!(!text.contains(KEY), "the key leaked: {text}");
    assert!(text.contains("[identifier hidden]"));
}

#[tokio::test]
async fn provider_message_is_cut() {
    let long_message = "word ".repeat(400);
    let (url, _) = server(vec![error(400, &long_message)]);
    let error = client(&url)
        .send_text("5511999999999", "hi")
        .await
        .expect_err("400");
    let EvolutionError::Response { message, .. } = error else {
        panic!("expected a response error");
    };
    assert!(
        message.chars().count() <= 120,
        "message too long: {}",
        message.len()
    );
}

#[tokio::test]
async fn network_error_does_not_show_the_address() {
    let port = {
        let listener = TcpListener::bind("127.0.0.1:0").expect("free port");
        listener.local_addr().expect("address").port()
    };
    let client = EvolutionClient::new(
        ConfigEvolution::new(
            format!("http://127.0.0.1:{port}"),
            "pop-atende",
            Secret::new(KEY.to_owned()),
        )
        .expect("configuration")
        .with_timeout(Duration::from_millis(300)),
    )
    .expect("client");
    let error = client.connection_state().await.expect_err("no server");
    let text = format!("{error} {error:?}");
    assert!(!text.contains("127.0.0.1"), "the address appeared: {text}");
    assert!(
        !text.contains("pop-atende"),
        "the instance appeared: {text}"
    );
}

#[tokio::test]
async fn success_response_above_the_cap_stops_reading() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("ephemeral port");
    let port = listener.local_addr().expect("address").port();
    let escritos = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let written = Arc::clone(&escritos);
    std::thread::spawn(move || {
        let Ok((flow, _)) = listener.accept() else {
            return;
        };
        let _ = read_request(&flow);
        let mut flow = &flow;
        let _ = flow.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
        );
        let frame = vec![b'a'; 65_536];
        for _ in 0..512 {
            let chunk_header = format!("{:x}\r\n", frame.len());
            if flow.write_all(chunk_header.as_bytes()).is_err()
                || flow.write_all(&frame).is_err()
                || flow.write_all(b"\r\n").is_err()
            {
                break;
            }
            written.fetch_add(frame.len() as u64, std::sync::atomic::Ordering::SeqCst);
        }
    });
    let client = EvolutionClient::new(
        ConfigEvolution::new(
            format!("http://127.0.0.1:{port}"),
            "pop-atende",
            Secret::new(KEY.to_owned()),
        )
        .expect("configuration")
        .with_timeout(Duration::from_secs(10)),
    )
    .expect("client");
    let error = client
        .connection_state()
        .await
        .expect_err("exceeded the cap");
    assert!(
        matches!(error, EvolutionError::ResponseTooLarge { cap } if cap == poph_evolution::DEFAULT_BODY_CAP)
    );
    let sent_bytes = escritos.load(std::sync::atomic::Ordering::SeqCst);
    assert!(
        sent_bytes < 32 * 1024 * 1024,
        "the client read the whole response ({sent_bytes} bytes)"
    );
}

#[tokio::test]
async fn connect_carries_the_number_and_returns_qr_and_code() {
    let (url, received) = server(vec![
        ok(json!({
            "pairingCode": "ABCD-1234",
            "code": "2@qr-text",
            "base64": "data:image/png;base64,AAAA",
            "count": 7,
        })),
        ok(json!({"code": "2@other", "pairingCode": null, "qrcode": {"count": "8"}})),
    ]);
    let with = client(&url)
        .connect(Some("+55 (11) 99999-8888"))
        .await
        .expect("pairing");
    assert_eq!(
        with.qr_base64.as_deref(),
        Some("data:image/png;base64,AAAA")
    );
    assert_eq!(with.qr_text.as_deref(), Some("2@qr-text"));
    assert_eq!(with.pairing_code.as_deref(), Some("ABCD-1234"));
    assert_eq!(with.counter, Some(7));
    let without_number = client(&url).connect(None).await.expect("without a number");
    assert_eq!(without_number.pairing_code, None);
    assert_eq!(
        without_number.counter,
        Some(8),
        "`count` as text is also read"
    );
    let requests = received.lock().unwrap();
    assert_eq!(
        requests[0].path(),
        "/instance/connect/pop-atende?number=5511999998888"
    );
    assert_eq!(requests[1].path(), "/instance/connect/pop-atende");
}

#[tokio::test]
async fn expiration_only_with_the_evolution_text() {
    let data = json!({"key": {"id": "MSG-7"}, "message": {}});
    let (url, received) = server(vec![error(400, "Invalid media type for this message")]);
    let error = client(&url)
        .download_attachment("MSG-7", &data, ATTACHMENT_CAP)
        .await
        .expect_err("400 without an expiration sign");
    assert!(
        matches!(error, EvolutionError::Response { status: 400, .. }),
        "it is not an expiration: {error:?}"
    );
    assert_eq!(
        received.lock().unwrap().len(),
        1,
        "an unrelated 400 is not retried"
    );
}

#[tokio::test]
async fn error_400_is_not_retried_and_does_not_leak_the_key() {
    let (url, received) = server(vec![error(400, "invalid number")]);
    let error = client(&url)
        .send_text("5511999999999", "hi")
        .await
        .expect_err("400 is definitive");
    assert_eq!(received.lock().unwrap().len(), 1);
    assert!(matches!(
        error,
        EvolutionError::Response { status: 400, .. }
    ));
    let text = format!("{error} {error:?}");
    assert!(!text.contains(KEY), "the key appeared in the error: {text}");
    assert!(!error.is_transient());
    assert!(matches!(
        error.to_integration("enviar_texto"),
        IntegrationError::Refused {
            transient: false,
            ..
        }
    ));
}

#[tokio::test]
async fn network_drop_does_not_hang_and_is_transient() {
    let port = {
        let listener = TcpListener::bind("127.0.0.1:0").expect("free port");
        listener.local_addr().expect("address").port()
    };
    let client = EvolutionClient::new(
        ConfigEvolution::new(
            format!("http://127.0.0.1:{port}"),
            "pop-atende",
            Secret::new(KEY.to_owned()),
        )
        .expect("configuration")
        .with_retries(0)
        .with_timeout(Duration::from_millis(300)),
    )
    .expect("client");
    let error = client
        .send_text("5511999999999", "hi")
        .await
        .expect_err("no server");
    assert!(matches!(error, EvolutionError::Network(_)));
    assert!(error.is_transient());
    assert!(matches!(
        error.to_integration("enviar_texto"),
        IntegrationError::Unavailable { .. }
    ));
}

#[tokio::test]
async fn file_goes_out_as_attachment_with_the_right_type() {
    let (url, received) = server(vec![
        ok(json!({"key": {"id": "ID-3"}})),
        ok(json!({"key": {"id": "ID-4"}})),
    ]);
    client(&url)
        .send_attachment(
            "5511999999999",
            b"%PDF-1.4 conteudo",
            "application/pdf",
            "orcamento.pdf",
            Some("here is the quote"),
        )
        .await
        .expect("media send");
    client(&url)
        .send_attachment("5511999999999", b"PNGDATA", "image/png", "", None)
        .await
        .expect("image send");
    let requests = received.lock().unwrap();
    assert_eq!(requests[0].path(), "/message/sendMedia/pop-atende");
    let body = requests[0].body_json();
    assert_eq!(body["mediatype"], "document");
    assert_eq!(body["mimetype"], "application/pdf");
    assert_eq!(body["fileName"], "orcamento.pdf");
    assert_eq!(body["caption"], "here is the quote");
    assert!(
        body["media"]
            .as_str()
            .expect("base64")
            .starts_with("JVBERi0")
    );
    let image = requests[1].body_json();
    assert_eq!(image["mediatype"], "image");
    assert_eq!(image["mimetype"], "image/png");
    assert_eq!(image["fileName"], "image.png");
}

#[tokio::test]
async fn document_sends_always_carry_file_name_and_mimetype() {
    let (url, received) = server(vec![ok(json!({"key": {"id": "ID-5"}}))]);
    client(&url)
        .send_attachment("5511999999999", b"raw-bytes", "   ", "   ", None)
        .await
        .expect("document send");
    let body = received.lock().unwrap()[0].body_json();
    assert_eq!(body["mediatype"], "document");
    assert_eq!(body["mimetype"], "application/octet-stream");
    assert_eq!(body["fileName"], "file");
}

#[tokio::test]
async fn file_above_the_cap_is_refused_before_leaving() {
    let (url, received) = server(vec![ok(json!({}))]);
    let cap = 4_096;
    let oversized = vec![0u8; 4_097];
    let error = client(&url)
        .send_attachment_with_cap(
            "5511999999999",
            &oversized,
            "application/pdf",
            "large.pdf",
            None,
            cap,
        )
        .await
        .expect_err("exceeds the cap");
    assert_eq!(
        error,
        EvolutionError::AttachmentTooLarge { bytes: 4_097, cap }
    );
    assert!(
        received.lock().unwrap().is_empty(),
        "nothing should have been sent"
    );
    let (url, received) = server(vec![ok(json!({"key": {"id": "ID-6"}}))]);
    let exact = vec![b'x'; cap as usize];
    client(&url)
        .send_attachment_with_cap(
            "5511999999999",
            &exact,
            "application/pdf",
            "exact.pdf",
            None,
            cap,
        )
        .await
        .expect("exactly the cap passes");
    assert_eq!(received.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn media_download_uses_the_media_timeout_and_bounds_attempts() {
    let attempts = poph_evolution::client::MEDIA_DOWNLOAD_RETRIES as usize + 1;
    let (url, received) = slow_server(attempts);
    let client = EvolutionClient::new(
        ConfigEvolution::new(url, "pop-atende", Secret::new(KEY.to_owned()))
            .expect("configuration")
            .with_download_timeout(Duration::from_millis(60))
            .with_retry_delay(Duration::ZERO),
    )
    .expect("client");
    let data = json!({"key": {"id": "MSG-TIMEOUT"}, "message": {}});
    let error = client
        .download_attachment("MSG-TIMEOUT", &data, ATTACHMENT_CAP)
        .await
        .expect_err("the slow download times out");
    assert!(
        matches!(error, EvolutionError::Network(ref reason) if reason.contains("timed out")),
        "{error:?}"
    );
    assert_eq!(
        received.lock().unwrap().len(),
        attempts,
        "the download is retried up to the configured bound after the timeout"
    );

    let (url, received) = slow_server(attempts);
    let mut bounded = ConfigEvolution::new(url, "pop-atende", Secret::new(KEY.to_owned()))
        .expect("configuration")
        .with_download_timeout(Duration::from_millis(200))
        .with_retry_delay(Duration::ZERO);
    bounded.download_budget = Duration::from_millis(50);
    let bounded = EvolutionClient::new(bounded).expect("client");
    let error = bounded
        .download_attachment("MSG-TIMEOUT", &data, ATTACHMENT_CAP)
        .await
        .expect_err("the slow download times out");
    assert!(
        matches!(error, EvolutionError::Network(ref reason) if reason.contains("timed out")),
        "{error:?}"
    );
    assert_eq!(
        received.lock().unwrap().len(),
        1,
        "the total download budget stops the retry"
    );
}

#[tokio::test]
async fn media_download_retries_transient_evolution_fetch_failures() {
    let content = b"%PDF-1.4 retried media";
    let body = encoded(content);
    let data = json!({"key": {"id": "MSG-RETRY"}, "message": {}});
    for message in [
        "TypeError: fetch failed",
        "Error: Connection terminated",
        "Error: socket hang up",
        "Error: connect ECONNREFUSED 127.0.0.1:443",
        "Error: connect ETIMEDOUT",
        "TimeoutError: request timed out",
        "Download Media failed, trying to retry in 5 seconds...",
    ] {
        let (url, received) = server(vec![
            evolution_failure(message),
            ok(json!({
                "base64": body,
                "mimetype": "application/pdf",
                "fileName": "retried.pdf",
            })),
        ]);
        let downloaded = client(&url)
            .download_attachment("MSG-RETRY", &data, ATTACHMENT_CAP)
            .await
            .unwrap_or_else(|error| panic!("{message}: {error:?}"));
        assert_eq!(downloaded.bytes, content, "{message}");
        assert_eq!(downloaded.mime, "application/pdf", "{message}");
        assert_eq!(downloaded.name.as_deref(), Some("retried.pdf"), "{message}");
        let requests = received.lock().unwrap();
        assert_eq!(requests.len(), 2, "{message}");
        for request in requests.iter() {
            assert_eq!(request.path(), "/chat/getBase64FromMediaMessage/pop-atende");
            assert_eq!(request.body_json()["message"]["key"]["id"], "MSG-RETRY");
        }
    }

    let (url, received) = server(vec![
        Script {
            code: 408,
            body: json!({"message": "request timeout"}).to_string(),
        },
        ok(json!({"base64": body, "mimetype": "application/pdf"})),
    ]);
    let downloaded = client(&url)
        .download_attachment("MSG-RETRY", &data, ATTACHMENT_CAP)
        .await
        .expect("408 is transient for media downloads");
    assert_eq!(downloaded.bytes, content);
    assert_eq!(received.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn media_download_exhausts_bounded_attempts_and_reports_response() {
    let data = json!({"key": {"id": "MSG-EXHAUST"}, "message": {}});
    let (url, received) = server(vec![
        evolution_media_failure(),
        evolution_media_failure(),
        evolution_media_failure(),
    ]);
    let error = client(&url)
        .download_attachment("MSG-EXHAUST", &data, ATTACHMENT_CAP)
        .await
        .expect_err("the media fetch failure is exhausted");
    assert!(
        matches!(
            error,
            EvolutionError::Response { status: 400, ref message }
                if message == "TypeError: fetch failed"
        ),
        "{error:?}"
    );
    let requests = received.lock().unwrap();
    assert_eq!(
        requests.len(),
        poph_evolution::client::MEDIA_DOWNLOAD_RETRIES as usize + 1,
        "the attempts are bounded"
    );
    assert!(requests.iter().all(|request| {
        request.path() == "/chat/getBase64FromMediaMessage/pop-atende"
            && request.body_json()["message"]["key"]["id"] == "MSG-EXHAUST"
    }));
}

#[tokio::test]
async fn media_download_does_not_sleep_past_the_budget_for_a_retry() {
    let (url, received) = server(vec![evolution_media_failure()]);
    let mut config = ConfigEvolution::new(url, "pop-atende", Secret::new(KEY.to_owned()))
        .expect("configuration")
        .with_download_timeout(Duration::from_secs(1))
        .with_retry_delay(Duration::from_secs(5));
    config.download_budget = Duration::from_millis(100);
    let client = EvolutionClient::new(config).expect("client");
    let data = json!({"key": {"id": "MSG-BUDGET"}, "message": {}});
    let started = std::time::Instant::now();
    let error = client
        .download_attachment("MSG-BUDGET", &data, ATTACHMENT_CAP)
        .await
        .expect_err("the retry backoff does not fit the budget");
    assert!(matches!(
        error,
        EvolutionError::Response { status: 400, .. }
    ));
    assert_eq!(received.lock().unwrap().len(), 1);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the retry must not sleep past the budget"
    );
}

async fn assert_single_attempt(step: Script, cap: u64) -> EvolutionError {
    let (url, received) = server(vec![step]);
    let data = json!({"key": {"id": "MSG-PERM"}, "message": {}});
    let error = client(&url)
        .download_attachment("MSG-PERM", &data, cap)
        .await
        .expect_err("a permanent failure does not succeed");
    assert_eq!(
        received.lock().unwrap().len(),
        1,
        "a permanent failure is attempted once"
    );
    error
}

#[tokio::test]
async fn permanent_media_failures_make_a_single_attempt() {
    let expired =
        assert_single_attempt(evolution_failure("Message not found"), ATTACHMENT_CAP).await;
    assert!(
        matches!(expired, EvolutionError::AttachmentExpired(ref message) if message == "Message not found"),
        "{expired:?}"
    );
    let expired_404 = assert_single_attempt(
        Script {
            code: 404,
            body: json!({"message": "Message not found"}).to_string(),
        },
        ATTACHMENT_CAP,
    )
    .await;
    assert!(
        matches!(expired_404, EvolutionError::AttachmentExpired(_)),
        "{expired_404:?}"
    );
    let expired_text =
        assert_single_attempt(evolution_failure("Media expired"), ATTACHMENT_CAP).await;
    assert!(
        matches!(expired_text, EvolutionError::AttachmentExpired(_)),
        "{expired_text:?}"
    );
    let not_found =
        assert_single_attempt(evolution_failure("Media not found"), ATTACHMENT_CAP).await;
    assert!(
        matches!(not_found, EvolutionError::AttachmentExpired(_)),
        "{not_found:?}"
    );
    let expired_with_fetch_text = assert_single_attempt(
        evolution_failure("Media expired: fetch failed"),
        ATTACHMENT_CAP,
    )
    .await;
    assert!(
        matches!(
            expired_with_fetch_text,
            EvolutionError::AttachmentExpired(_)
        ),
        "{expired_with_fetch_text:?}"
    );

    for message in [
        "The message is not of the media type",
        "Invalid media key",
        "Invalid request",
        "Invalid media type for this message",
    ] {
        let error = assert_single_attempt(evolution_failure(message), ATTACHMENT_CAP).await;
        match &error {
            EvolutionError::Response {
                status: 400,
                message: got,
            } => assert_eq!(got, message),
            other => panic!("unexpected error for {message}: {other:?}"),
        }
    }

    for (status, message) in [(401, "Unauthorized"), (403, "Forbidden")] {
        let error = assert_single_attempt(error(status, message), ATTACHMENT_CAP).await;
        assert!(
            matches!(error, EvolutionError::Response { status: got, .. } if got == status),
            "{error:?}"
        );
    }

    let missing = assert_single_attempt(ok(json!({"unexpected": true})), ATTACHMENT_CAP).await;
    assert!(
        matches!(missing, EvolutionError::InvalidResponse(_)),
        "{missing:?}"
    );
    let invalid = assert_single_attempt(ok(json!({"base64": "%%%"})), ATTACHMENT_CAP).await;
    assert!(
        matches!(invalid, EvolutionError::InvalidResponse(_)),
        "{invalid:?}"
    );
    let too_large = assert_single_attempt(ok(json!({"base64": encoded(b"12345")})), 4).await;
    assert!(
        matches!(
            too_large,
            EvolutionError::AttachmentTooLarge { bytes: 5, cap: 4 }
        ),
        "{too_large:?}"
    );
}

#[test]
fn media_download_timeout_defaults_to_ten_minutes_and_is_configurable() {
    let config = ConfigEvolution::new(
        "http://127.0.0.1:9",
        "pop-atende",
        Secret::new(KEY.to_owned()),
    )
    .expect("configuration");
    assert_eq!(
        config.download_timeout,
        poph_evolution::client::MEDIA_DOWNLOAD_TIMEOUT
    );
    assert_eq!(config.download_timeout, Duration::from_secs(600));
    assert_eq!(
        config.download_budget,
        poph_evolution::client::MEDIA_DOWNLOAD_BUDGET
    );
    assert_eq!(config.download_budget, Duration::from_secs(960));
    assert_eq!(config.attachment_cap, ATTACHMENT_CAP);
    assert_eq!(config.retry_delay, Duration::from_millis(500));
    assert_eq!(poph_evolution::client::MEDIA_DOWNLOAD_RETRIES, 2);
    let config = config
        .with_download_timeout(Duration::from_secs(5))
        .with_attachment_cap(2_048)
        .with_retry_delay(Duration::from_millis(25));
    assert_eq!(config.download_timeout, Duration::from_secs(5));
    assert_eq!(config.attachment_cap, 2_048);
    assert_eq!(config.retry_delay, Duration::from_millis(25));
}

#[tokio::test]
async fn attachment_is_downloaded_and_the_cap_is_checked_before_decoding() {
    let content = b"%PDF-1.4 nota";
    let encoded = {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.encode(content)
    };
    let data = json!({
        "key": {"id": "MSG-1"},
        "message": {"documentMessage": {"mimetype": "application/pdf"}},
    });

    let (url, received) = server(vec![ok(json!({
        "base64": encoded,
        "mimetype": "application/pdf",
        "fileName": "nota.pdf",
    }))]);
    let downloaded = client(&url)
        .download_attachment("MSG-1", &data, ATTACHMENT_CAP)
        .await
        .expect("download");
    assert_eq!(downloaded.bytes, content);
    assert_eq!(downloaded.mime, "application/pdf");
    assert_eq!(downloaded.name.as_deref(), Some("nota.pdf"));
    {
        let requests = received.lock().unwrap();
        assert_eq!(
            requests[0].path(),
            "/chat/getBase64FromMediaMessage/pop-atende"
        );
        assert_eq!(requests[0].body_json()["message"]["key"]["id"], "MSG-1");
    }

    let (url, _) = server(vec![ok(json!({"base64": encoded}))]);
    let error = client(&url)
        .download_attachment("MSG-1", &data, 4)
        .await
        .expect_err("exceeds the cap");
    assert!(matches!(error, EvolutionError::AttachmentTooLarge { .. }));

    let exact = vec![b'x'; 4_096];
    let exact_encoded = {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.encode(&exact)
    };
    let (url, _) = server(vec![ok(json!({
        "base64": format!("data:application/pdf;base64,{exact_encoded}"),
    }))]);
    let downloaded = client(&url)
        .download_attachment("MSG-1", &data, 4_096)
        .await
        .expect("a body of exactly the cap passes");
    assert_eq!(downloaded.bytes, exact);
    let oversized = vec![b'x'; 4_097];
    let oversized_encoded = {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.encode(&oversized)
    };
    let (url, _) = server(vec![ok(json!({"base64": oversized_encoded}))]);
    let error = client(&url)
        .download_attachment("MSG-1", &data, 4_096)
        .await
        .expect_err("one byte above the cap is refused");
    assert!(matches!(error, EvolutionError::AttachmentTooLarge { .. }));
}

#[tokio::test]
async fn expired_attachment_in_evolution_becomes_a_final_error() {
    let data = json!({"key": {"id": "MSG-2"}, "message": {}});
    let (url, received) = server(vec![error(404, "Message not found")]);
    let error = client(&url)
        .download_attachment("MSG-2", &data, ATTACHMENT_CAP)
        .await
        .expect_err("expired");
    assert!(matches!(error, EvolutionError::AttachmentExpired(_)));
    assert_eq!(
        received.lock().unwrap().len(),
        1,
        "an expired media is not retried"
    );
    assert!(
        !error.is_transient(),
        "repeating does not bring the media back"
    );
    assert!(matches!(
        error.to_integration("baixar_midia"),
        IntegrationError::Refused {
            ref code,
            transient: false,
            ..
        } if code == "expired_media"
    ));
}

#[tokio::test]
async fn connection_state_is_read_and_health_follows() {
    let (url, _) = server(vec![ok(json!({"instance": {"state": "open"}}))]);
    let opened = client(&url).connection_state().await.expect("state");
    assert_eq!(opened, "open");

    let (url, _) = server(vec![ok(json!({"instance": {"state": "close"}}))]);
    let closed = client(&url).connection_state().await.expect("state");
    assert_eq!(closed, "close");
}

#[tokio::test]
async fn ready_channel_delivers_text_to_the_server() {
    let (url, received) = server(vec![ok(json!({"key": {"id": "ID-4"}}))]);
    let channel = channel(&url);
    channel
        .send_text(SendText {
            idempotency: "turn-1:1".to_owned(),
            peer: "5511999999999".to_owned(),
            text: "**hello**".to_owned(),
            reply: None,
        })
        .await
        .expect("send through the contract");
    let requests = received.lock().unwrap();
    assert_eq!(requests[0].body_json()["text"], "*hello*");
}

#[tokio::test]
async fn agent_file_goes_out_from_the_library_and_refuses_a_missing_blob() {
    let root = std::env::temp_dir().join(format!("poph-evolution-{}", std::process::id()));
    let org = root.join("org_test");
    std::fs::create_dir_all(&org).expect("blob folder");
    let sha = "a".repeat(64);
    std::fs::write(org.join(&sha), b"file content").expect("blob");

    let (url, received) = server(vec![ok(json!({"key": {"id": "ID-5"}}))]);
    let channel = WhatsAppEvolution::new(
        client(&url),
        ChannelConfig::new(
            IntegrationId::generate(),
            Secret::new("webhook-secret".to_owned()),
        )
        .expect("configuration"),
        Arc::new(DiskBlobs::new(&root)),
    );
    channel
        .send_file(SendFile {
            idempotency: "turn-2:1".to_owned(),
            peer: "5511999999999".to_owned(),
            name: "contract.pdf".to_owned(),
            mime: "application/pdf".to_owned(),
            size_bytes: 18,
            sha256: sha.clone(),
            blob_ref: format!("org_test/{sha}"),
            caption: None,
            reply: None,
        })
        .await
        .expect("file send");
    {
        let requests = received.lock().unwrap();
        assert_eq!(requests[0].body_json()["fileName"], "contract.pdf");
    }

    let error = channel
        .send_file(SendFile {
            idempotency: "turn-2:2".to_owned(),
            peer: "5511999999999".to_owned(),
            name: "missing.pdf".to_owned(),
            mime: "application/pdf".to_owned(),
            size_bytes: 1,
            sha256: "b".repeat(64),
            blob_ref: format!("org_test/{}", "b".repeat(64)),
            caption: None,
            reply: None,
        })
        .await
        .expect_err("missing blob");
    assert!(matches!(error, IntegrationError::Refused { .. }));
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn refused_presence_does_not_bring_down_the_message() {
    let (url, _) = server(vec![error(400, "presence not supported")]);
    let channel = channel(&url);
    channel
        .set_presence(SetPresence {
            peer: "5511999999999".to_owned(),
            state: Presence::Typing,
        })
        .await
        .expect("presence is optional");
}

#[tokio::test]
async fn receipt_returns_the_id_of_text_and_attachment_and_presence_without_id() {
    let (url, _) = server(vec![
        ok(json!({"key": {"id": "MSG-TEXT-1"}})),
        ok(json!({"key": {"id": "MSG-MEDIA-2"}})),
        ok(json!({})),
    ]);
    let channel = channel(&url);

    let text = channel
        .send_with_receipt(OutboundCommand::Text(SendText {
            idempotency: "turn-3:1".to_owned(),
            peer: "5511999999999".to_owned(),
            text: "with id".to_owned(),
            reply: None,
        }))
        .await
        .expect("text send");
    assert_eq!(text.as_deref(), Some("MSG-TEXT-1"));

    let root = std::env::temp_dir().join(format!("poph-evolution-recibo-{}", std::process::id()));
    let org = root.join("org_receipt");
    std::fs::create_dir_all(&org).expect("blob folder");
    let sha = "e".repeat(64);
    std::fs::write(org.join(&sha), b"content").expect("blob");
    let attachment_channel = WhatsAppEvolution::new(
        client(&url),
        ChannelConfig::new(
            IntegrationId::generate(),
            Secret::new("webhook-secret".to_owned()),
        )
        .expect("configuration"),
        Arc::new(DiskBlobs::new(&root)),
    );
    let attachment = attachment_channel
        .send_with_receipt(OutboundCommand::File(SendFile {
            idempotency: "turn-3:2".to_owned(),
            peer: "5511999999999".to_owned(),
            name: "receipt.pdf".to_owned(),
            mime: "application/pdf".to_owned(),
            size_bytes: 8,
            sha256: sha.clone(),
            blob_ref: format!("org_receipt/{sha}"),
            caption: None,
            reply: None,
        }))
        .await
        .expect("file send");
    assert_eq!(attachment.as_deref(), Some("MSG-MEDIA-2"));
    let _ = std::fs::remove_dir_all(&root);

    let presence = channel
        .send_with_receipt(OutboundCommand::Presence(SetPresence {
            peer: "5511999999999".to_owned(),
            state: Presence::Paused,
        }))
        .await
        .expect("presence is optional");
    assert_eq!(presence, None);
}

#[tokio::test]
async fn start_marks_ready_and_points_the_webhook() {
    let (url, received) = server(vec![
        ok(json!({"instance": {"state": "open"}})),
        ok(json!({"webhook": {"enabled": true}})),
    ]);
    let channel = WhatsAppEvolution::new(
        client(&url),
        ChannelConfig::new(
            IntegrationId::generate(),
            Secret::new("webhook-secret".to_owned()),
        )
        .expect("configuration")
        .with_webhook("https://harness.exemplo/v1/webhooks/whatsapp"),
        Arc::new(DiskBlobs::new("/tmp/poph-evolution-without-blobs")),
    );
    assert_eq!(channel.state(), IntegrationState::Starting);
    let state = channel.start().await.expect("start");
    assert_eq!(state, "open");
    assert_eq!(channel.state(), IntegrationState::Ready);

    let requests = received.lock().unwrap();
    assert_eq!(requests[0].path(), "/instance/connectionState/pop-atende");
    assert_eq!(requests[1].path(), "/webhook/set/pop-atende");
    let body = requests[1].body_json();
    assert_eq!(
        body["webhook"]["url"],
        "https://harness.exemplo/v1/webhooks/whatsapp"
    );
    assert_eq!(
        body["webhook"]["headers"]["X-Evolution-Webhook-Secret"],
        "webhook-secret"
    );
}

#[tokio::test]
async fn closed_instance_leaves_the_channel_starting() {
    let (url, _) = server(vec![ok(json!({"instance": {"state": "connecting"}}))]);
    let channel = channel(&url);
    assert_eq!(channel.start().await.expect("start"), "connecting");
    assert_eq!(channel.state(), IntegrationState::Starting);
}

#[tokio::test]
async fn health_follows_the_instance_state() {
    let (url, _) = server(vec![ok(json!({"instance": {"state": "open"}}))]);
    let health = channel(&url).health().await.expect("health");
    assert!(health.ok);

    let (url, _) = server(vec![ok(json!({"instance": {"state": "close"}}))]);
    let health = channel(&url).health().await.expect("health");
    assert!(!health.ok);

    let (url, _) = server(vec![error(500, "offline"), error(500, "offline")]);
    let error = channel(&url).health().await.expect_err("provider error");
    assert!(matches!(
        error,
        IntegrationError::Refused {
            transient: true,
            ..
        }
    ));
}

#[test]
fn webhook_with_a_wrong_secret_is_refused_before_reading() {
    let channel = channel("http://127.0.0.1:1");
    let body = json!({"event": "messages.upsert", "data": {}});
    assert!(channel.receive_webhook(None, &body).is_err());
    assert!(
        channel
            .receive_webhook(Some("another-secret"), &body)
            .is_err()
    );
    assert!(
        check_secret(
            &Secret::new("webhook-secret".to_owned()),
            Some("webhook-secret")
        )
        .is_ok()
    );
}

#[test]
fn valid_webhook_updates_the_channel_state() {
    let channel = channel("http://127.0.0.1:1");
    let connected = json!({"event": "connection.update", "data": {"state": "open"}});
    channel
        .receive_webhook(Some("webhook-secret"), &connected)
        .expect("authenticated webhook");
    assert_eq!(channel.state(), IntegrationState::Ready);

    let disconnected = json!({"event": "connection.update", "data": {"state": "close"}});
    channel
        .receive_webhook(Some("webhook-secret"), &disconnected)
        .expect("authenticated webhook");
    assert_eq!(channel.state(), IntegrationState::Starting);
}

#[derive(Default)]
struct Collector {
    events: Mutex<Vec<IntegrationEvent>>,
}

impl EventSink for Collector {
    fn receive(&self, event: IntegrationEvent) {
        self.events.lock().unwrap().push(event);
    }
}

#[tokio::test]
async fn message_with_image_is_delivered_with_the_downloaded_attachment() {
    let content = b"PNGDATA";
    let encoded = {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.encode(content)
    };
    let (url, _) = server(vec![ok(json!({
        "base64": encoded,
        "mimetype": "image/png",
    }))]);
    let channel = channel(&url);
    let body = json!({
        "event": "messages.upsert",
        "instance": "pop-atende",
        "data": {
            "key": {"id": "MSG-9", "remoteJid": "5511999999999@s.whatsapp.net", "fromMe": false},
            "message": {"imageMessage": {"mimetype": "image/png", "caption": "look at the product"}},
            "messageTimestamp": 1_795_000_000u64,
        }
    });
    let decision = channel
        .receive_webhook(Some("webhook-secret"), &body)
        .expect("webhook");
    let collector = Collector::default();
    channel.receive_and_deliver(decision, &collector).await;

    let events = collector.events.lock().unwrap();
    assert_eq!(events.len(), 1);
    let IntegrationEvent::Inbound(event) = &events[0] else {
        panic!("expected an inbound");
    };
    assert_eq!(event.text, "look at the product");
    assert_eq!(event.attachments.len(), 1);
    assert_eq!(event.validate(), Ok(()));
}

#[tokio::test]
async fn failing_attachment_does_not_prevent_the_message_from_arriving() {
    let (url, _) = server(vec![error(404, "Message not found")]);
    let channel = channel(&url);
    let body = json!({
        "event": "messages.upsert",
        "data": {
            "key": {"id": "MSG-10", "remoteJid": "5511999999999@s.whatsapp.net"},
            "message": {"documentMessage": {"mimetype": "application/pdf", "fileName": "nota.pdf",
                        "caption": "the note I received"}},
            "messageTimestamp": 1_795_000_000u64,
        }
    });
    let decision = channel
        .receive_webhook(Some("webhook-secret"), &body)
        .expect("webhook");
    let collector = Collector::default();
    channel.receive_and_deliver(decision, &collector).await;
    let events = collector.events.lock().unwrap();
    let IntegrationEvent::Inbound(event) = &events[0] else {
        panic!("expected an inbound");
    };
    assert_eq!(
        event.text,
        format!(
            "the note I received\n{}",
            poph_types::UnsupportedContent::FileUnavailable.history_text()
        )
    );
    assert!(
        event.attachments.is_empty(),
        "without attachment, but with the text"
    );
}

#[tokio::test]
async fn attachment_above_the_channel_cap_adds_file_too_large_history() {
    let (url, _) = server(vec![ok(json!({
        "base64": "aGk=",
        "mimetype": "application/pdf",
    }))]);
    let config = ChannelConfig::new(
        IntegrationId::generate(),
        Secret::new("webhook-secret".to_owned()),
    )
    .expect("channel configuration")
    .with_attachment_cap(1);
    let channel = WhatsAppEvolution::new(
        client(&url),
        config,
        Arc::new(DiskBlobs::new("/tmp/poph-evolution-tests-without-blobs")),
    );
    let body = json!({
        "event": "messages.upsert",
        "data": {
            "key": {"id": "MSG-11", "remoteJid": "5511999999999@s.whatsapp.net"},
            "message": {"imageMessage": {
                "mimetype": "image/png",
                "caption": "too large",
                "fileLength": 2,
            }},
            "messageTimestamp": 1_795_000_000u64,
        }
    });
    let decision = channel
        .receive_webhook(Some("webhook-secret"), &body)
        .expect("webhook");
    let collector = Collector::default();
    channel.receive_and_deliver(decision, &collector).await;
    let events = collector.events.lock().unwrap();
    let IntegrationEvent::Inbound(event) = &events[0] else {
        panic!("expected an inbound");
    };
    assert_eq!(
        event.text,
        format!(
            "too large\n{}",
            poph_types::UnsupportedContent::FileTooLarge.history_text()
        )
    );
    assert!(event.attachments.is_empty());
}

#[tokio::test]
async fn unaccepted_document_type_arrives_with_file_history_text() {
    let channel = channel("http://127.0.0.1:1");
    let body = json!({
        "event": "messages.upsert",
        "data": {
            "key": {"id": "MSG-12", "remoteJid": "5511999999999@s.whatsapp.net"},
            "message": {"documentMessage": {
                "mimetype": "application/zip",
                "fileName": "archive.zip",
                "caption": "the archive",
            }},
            "messageTimestamp": 1_795_000_000u64,
        }
    });
    let decision = channel
        .receive_webhook(Some("webhook-secret"), &body)
        .expect("webhook");
    let collector = Collector::default();
    channel.receive_and_deliver(decision, &collector).await;
    let events = collector.events.lock().unwrap();
    let IntegrationEvent::Inbound(event) = &events[0] else {
        panic!("expected an inbound");
    };
    assert_eq!(
        event.text,
        format!(
            "the archive\n{}",
            poph_types::UnsupportedContent::File.history_text()
        )
    );
    assert!(event.attachments.is_empty());
}

#[tokio::test]
async fn download_retry_success_is_delivered_with_the_attachment() {
    let content = b"PNGDATA";
    let encoded = {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.encode(content)
    };
    let (url, received) = server(vec![
        error(500, "instability"),
        ok(json!({
            "base64": encoded,
            "mimetype": "image/png",
        })),
    ]);
    let channel = channel(&url);
    let body = json!({
        "event": "messages.upsert",
        "data": {
            "key": {"id": "MSG-13", "remoteJid": "5511999999999@s.whatsapp.net"},
            "message": {"imageMessage": {"mimetype": "image/png"}},
            "messageTimestamp": 1_795_000_000u64,
        }
    });
    let decision = channel
        .receive_webhook(Some("webhook-secret"), &body)
        .expect("webhook");
    let collector = Collector::default();
    channel.receive_and_deliver(decision, &collector).await;
    assert_eq!(received.lock().unwrap().len(), 2);
    let events = collector.events.lock().unwrap();
    let IntegrationEvent::Inbound(event) = &events[0] else {
        panic!("expected an inbound");
    };
    assert_eq!(event.attachments.len(), 1);
}

#[tokio::test]
async fn state_event_from_the_webhook_is_forwarded_to_the_sink() {
    let channel = channel("http://127.0.0.1:1");
    let body = json!({"event": "connection.update", "data": {"state": "open"}});
    let decision = channel
        .receive_webhook(Some("webhook-secret"), &body)
        .expect("webhook");
    let collector = Collector::default();
    channel.receive_and_deliver(decision, &collector).await;
    let events = collector.events.lock().unwrap();
    assert!(matches!(events[0], IntegrationEvent::State(_)));
}

#[test]
fn body_without_a_customer_message_does_not_become_an_event() {
    let body = json!({"event": "messages.upsert", "data": {
        "key": {"id": "MSG-11", "remoteJid": "5511999999999@s.whatsapp.net"},
        "message": {"reactionMessage": {"text": "👍"}},
        "messageTimestamp": 1_795_000_000u64,
    }});
    let policy = poph_evolution::Policy::default();
    assert!(matches!(
        interpret(IntegrationId::generate(), &body, &policy),
        poph_evolution::Decision::Ignored(_)
    ));
}

#[test]
fn attachment_source_accepts_only_a_relative_path() {
    let source = DiskBlobs::new("/tmp");
    assert!(matches!(
        AttachmentSource::read(&source, "../../etc/passwd"),
        Err(EvolutionError::BlobUnreadable { .. })
    ));
}

#[tokio::test]
async fn nested_403_duplicate_instance_is_recognized() {
    let (url, _) = server(vec![Script {
        code: 403,
        body: r#"{"status":403,"error":"Forbidden","response":{"message":["This name \"x\" is already in use."]}}"#.to_owned(),
    }]);
    let error = client(&url).create_instance().await.expect_err("403");
    assert!(error.instance_already_exists(), "{error:?}");
    assert!(!error.instance_not_found(), "{error:?}");
}

#[tokio::test]
async fn nested_403_with_only_refused_is_not_a_duplicate_instance() {
    let (url, _) = server(vec![Script {
        code: 403,
        body: r#"{"status":403,"error":"Forbidden","response":{"message":["refused"]}}"#.to_owned(),
    }]);
    let error = client(&url).create_instance().await.expect_err("403");
    assert!(!error.instance_already_exists(), "{error:?}");
}

#[tokio::test]
async fn nested_message_hides_key_and_identifiers() {
    let (url, _) = server(vec![Script {
        code: 403,
        body: json!({
            "status": 403,
            "error": "Forbidden",
            "response": {"message": [format!("refused for 5511999998888@s.whatsapp.net with {KEY}")]},
        })
        .to_string(),
    }]);
    let error = client(&url).create_instance().await.expect_err("403");
    let text = format!("{error} {error:?}");
    assert!(text.contains("[key hidden]"), "{text}");
    assert!(text.contains("[identifier hidden]"), "{text}");
    assert!(!text.contains(KEY), "{text}");
    assert!(!text.contains("5511999998888"), "{text}");
}

#[tokio::test]
async fn nested_404_missing_instance_is_recognized_only_on_404() {
    let (url, _) = server(vec![Script {
        code: 404,
        body: r#"{"status":404,"error":"Not Found","response":{"message":["The \"x\" instance does not exist"]}}"#.to_owned(),
    }]);
    let error = client(&url).disconnect().await.expect_err("404");
    assert!(error.instance_not_found(), "{error:?}");

    let (url, _) = server(vec![Script {
        code: 403,
        body: r#"{"status":404,"error":"Not Found","response":{"message":["The \"x\" instance does not exist"]}}"#.to_owned(),
    }]);
    let error = client(&url).disconnect().await.expect_err("403");
    assert!(!error.instance_not_found(), "{error:?}");
}

#[tokio::test]
async fn create_instance_sends_groups_ignore_and_optional_number() {
    let (url, received) = server(vec![ok(json!({})), ok(json!({}))]);
    let client = client(&url);
    client.create_instance().await.expect("create");
    client
        .create_instance_with_number(Some("5511 9999-0000"))
        .await
        .expect("create with number");
    let requests = received.lock().unwrap();
    assert_eq!(requests[0].body_json()["groupsIgnore"], json!(true));
    assert!(requests[0].body_json().get("number").is_none());
    assert_eq!(requests[1].body_json()["groupsIgnore"], json!(true));
    assert_eq!(requests[1].body_json()["number"], json!("551199990000"));
}

#[tokio::test]
async fn apply_instance_settings_posts_the_six_fields() {
    let (url, received) = server(vec![ok(json!({}))]);
    client(&url)
        .apply_instance_settings()
        .await
        .expect("settings");
    let requests = received.lock().unwrap();
    assert_eq!(requests[0].path(), "/settings/set/pop-atende");
    let body = requests[0].body_json();
    assert_eq!(body["groupsIgnore"], json!(true));
    for field in [
        "rejectCall",
        "alwaysOnline",
        "readMessages",
        "readStatus",
        "syncFullHistory",
    ] {
        assert_eq!(body[field], json!(false), "{field}");
    }
}

#[tokio::test]
async fn owner_phone_reads_the_matching_instance_digits() {
    let (url, _) = server(vec![
        ok(json!([
            {"instance": {"instanceName": "other", "ownerJid": "5511000000000@s.whatsapp.net"}},
            {"instance": {"instanceName": "pop-atende", "ownerJid": "5511999998888@s.whatsapp.net"}},
        ])),
        ok(json!([
            {"instance": {"instanceName": "pop-atende", "ownerJid": ""}},
        ])),
        ok(json!([
            {"instance": {"instanceName": "other", "ownerJid": "5511000000000@s.whatsapp.net"}},
        ])),
        ok(json!([
            {"instanceName": "pop-atende", "ownerJid": "5511777777777@s.whatsapp.net"},
        ])),
    ]);
    let client = client(&url);
    assert_eq!(client.owner_phone().await.as_deref(), Some("5511999998888"));
    assert_eq!(client.owner_phone().await, None);
    assert_eq!(client.owner_phone().await, None);
    assert_eq!(client.owner_phone().await.as_deref(), Some("5511777777777"));
}

#[tokio::test]
async fn owner_phone_matches_the_top_level_name_evolution_237_answers() {
    let (url, _) = server(vec![ok(json!([
        {"name": "other", "ownerJid": "5511000000000@s.whatsapp.net"},
        {"name": "pop-atende", "ownerJid": "5511999998888@s.whatsapp.net"},
    ]))]);
    let client = client(&url);
    assert_eq!(
        client.owner_phone().await.as_deref(),
        Some("5511999998888"),
        "the matching instance wins, not the last one of the list"
    );
}

#[tokio::test]
async fn owner_phone_queries_fetch_instances_with_the_encoded_instance_name() {
    let instance = "poph loja/um?x=1&y=2";
    let (url, received) = server(vec![ok(json!([
        {"name": "other", "ownerJid": "5511000000000@s.whatsapp.net"},
        {"name": instance, "ownerJid": "5511999998888@s.whatsapp.net"},
    ]))]);
    let client = EvolutionClient::new(
        ConfigEvolution::new(&url, instance, Secret::new(KEY.to_owned()))
            .expect("valid configuration")
            .with_timeout(Duration::from_secs(5))
            .with_retry_delay(Duration::ZERO),
    )
    .expect("client");
    assert_eq!(client.owner_phone().await.as_deref(), Some("5511999998888"));
    let requests = received.lock().unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method(), "GET");
    assert_eq!(
        requests[0].path(),
        "/instance/fetchInstances?instanceName=poph%20loja%2Fum%3Fx%3D1%26y%3D2"
    );
}

#[tokio::test]
async fn owner_phone_uses_an_unnamed_element_only_when_the_response_has_one_element() {
    let (url, _) = server(vec![
        ok(json!([
            {"ownerJid": "5511111111111@s.whatsapp.net"},
            {"ownerJid": "5521222222222@s.whatsapp.net"},
        ])),
        ok(json!([
            {"ownerJid": "5511999998888@s.whatsapp.net"},
        ])),
        ok(json!([
            {"name": "other", "ownerJid": "5511000000000@s.whatsapp.net"},
            {"ownerJid": "5511999998888@s.whatsapp.net"},
        ])),
        ok(json!({"instance": {"ownerJid": "5511777777777@s.whatsapp.net"}})),
    ]);
    let client = client(&url);
    assert_eq!(
        client.owner_phone().await,
        None,
        "several unnamed elements must not give a phone"
    );
    assert_eq!(
        client.owner_phone().await.as_deref(),
        Some("5511999998888"),
        "a single unnamed element is the answer"
    );
    assert_eq!(
        client.owner_phone().await,
        None,
        "a named other instance and an unnamed element are two elements"
    );
    assert_eq!(
        client.owner_phone().await.as_deref(),
        Some("5511777777777"),
        "a single unnamed object is the answer"
    );
}

#[tokio::test]
async fn owner_phone_accepts_jid_and_numeric_owner_formats() {
    let (url, _) = server(vec![
        ok(json!([
            {"name": "pop-atende", "ownerJid": "5521973900086@s.whatsapp.net"},
        ])),
        ok(json!([
            {"instance": {
                "instanceName": "pop-atende",
                "ownerJid": "5521973900086:12@s.whatsapp.net"
            }},
        ])),
        ok(json!([
            {"name": "pop-atende", "ownerJid": 5521973900086u64},
        ])),
    ]);
    let client = client(&url);
    assert_eq!(client.owner_phone().await.as_deref(), Some("5521973900086"));
    assert_eq!(client.owner_phone().await.as_deref(), Some("5521973900086"));
    assert_eq!(client.owner_phone().await.as_deref(), Some("5521973900086"));
}

fn reaction_fixture(name: &str) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/reactions")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(path).expect("reaction fixture"))
        .expect("reaction fixture is JSON")
}

#[tokio::test]
async fn reaction_send_and_lookup_follow_the_measured_contract() {
    let own = "5511000000000@s.whatsapp.net";
    let sent = json!({
        "key": {"id": "MSG-REACTION-ADD", "remoteJid": own, "fromMe": true},
        "pushName": "Test",
        "status": "PENDING",
        "message": {
            "reactionMessage": {
                "key": {"id": "MSG-TARGET-0001", "remoteJid": own, "fromMe": true},
                "text": "👍",
                "senderTimestampMs": 1_797_226_636_157u64
            }
        },
        "messageType": "reactionMessage",
        "messageTimestamp": 1_797_226_636u64,
        "instanceId": "00000000-0000-0000-0000-000000000000",
        "source": "web"
    });
    let page = json!({"messages": reaction_fixture("find_page.json")});
    let (url, received) = server(vec![ok(sent.clone()), ok(sent.clone()), ok(sent), ok(page)]);
    let client = client(&url);
    let key = ReactionKey {
        id: "MSG-TARGET-0001".to_owned(),
        remote_jid: own.to_owned(),
        from_me: true,
    };

    let add = client
        .send_reaction(&key, None, "👍")
        .await
        .expect("reaction add");
    assert_eq!(add.envelope_id.as_deref(), Some("MSG-REACTION-ADD"));
    assert_eq!(add.timestamp_seconds, Some(1_797_226_636));

    client
        .send_reaction(&key, None, "")
        .await
        .expect("reaction removal");
    client
        .send_reaction(&key, Some("5511000000001@s.whatsapp.net"), "❤️")
        .await
        .expect("group reaction");

    let since = 1_797_226_000_000i64;
    let until = 1_797_227_000_000i64;
    let page = client
        .find_reactions("5511000000000", since, until, 1)
        .await
        .expect("reaction lookup");
    assert_eq!(page.raw["messages"]["total"], json!(3));
    assert_eq!(page.records.len(), 3);
    assert_eq!(page.records[0].envelope_id, "MSG-REACTION-REMOVE");
    assert_eq!(page.records[0].emoji, "");
    assert_eq!(page.records[1].envelope_id, "MSG-REACTION-ADD");
    assert_eq!(page.records[1].emoji, "👍");
    assert_eq!(page.records[1].ts_ms, 1_797_226_636_157);
    assert_eq!(page.records[2].envelope_id, "MSG-REACTION-CHANGE");
    assert_eq!(page.records[2].emoji, "❤️");
    assert_eq!(page.records[0].target_id, "MSG-TARGET-0001");
    assert_eq!(page.records[0].chat, "5511000000000");

    let requests = received.lock().unwrap();
    assert_eq!(requests.len(), 4);
    assert_eq!(requests[0].method(), "POST");
    assert_eq!(requests[0].path(), "/message/sendReaction/pop-atende");
    assert_eq!(
        requests[0].body_json(),
        json!({
            "key": {
                "id": "MSG-TARGET-0001",
                "remoteJid": own,
                "fromMe": true
            },
            "reaction": "👍"
        })
    );
    assert_eq!(requests[1].body_json()["reaction"], json!(""));
    assert!(requests[1].body_json()["key"].get("participant").is_none());
    assert_eq!(requests[2].body_json()["reaction"], json!("❤️"));
    assert_eq!(
        requests[2].body_json()["key"]["participant"],
        json!("5511000000001@s.whatsapp.net")
    );
    assert_eq!(requests[3].method(), "POST");
    assert_eq!(requests[3].path(), "/chat/findMessages/pop-atende");
    assert_eq!(
        requests[3].body_json(),
        json!({
            "where": {
                "messageType": "reactionMessage",
                "key": {
                    "remoteJid": "5511000000000",
                    "remoteJidAlt": "5511000000000"
                },
                "messageTimestamp": {"gte": since, "lte": until}
            },
            "page": 1,
            "offset": 50
        })
    );
}

#[tokio::test]
async fn disable_webhook_posts_disabled_with_empty_url() {
    let (url, received) = server(vec![ok(json!({"enabled": false, "url": ""}))]);
    let answer = client(&url)
        .disable_webhook()
        .await
        .expect("webhook disabled");
    assert_eq!(answer["enabled"], json!(false));

    let requests = received.lock().unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method(), "POST");
    assert_eq!(requests[0].path(), "/webhook/set/pop-atende");
    assert_eq!(
        requests[0].headers.get("apikey").map(String::as_str),
        Some(KEY)
    );
    assert_eq!(
        requests[0].body_json(),
        json!({"webhook": {"enabled": false, "url": "", "events": []}})
    );
}

#[tokio::test]
async fn disable_webhook_maps_401_to_response_error() {
    let (url, received) = server(vec![error(401, "Unauthorized")]);
    let failure = client(&url).disable_webhook().await.unwrap_err();
    assert!(matches!(
        failure,
        EvolutionError::Response { status: 401, .. }
    ));
    assert_eq!(received.lock().unwrap().len(), 1);
}

fn message_records(count: usize) -> Vec<Value> {
    (0..count)
        .map(|index| {
            json!({
                "key": {"id": format!("MSG-{index}"), "remoteJid": "5511@s.whatsapp.net"},
                "messageTimestamp": 1_797_226_636u64,
                "messageType": "conversation",
                "message": {"conversation": "hi"},
            })
        })
        .collect()
}

#[tokio::test]
async fn find_messages_window_posts_the_window_and_reports_pagination() {
    let since = 1_797_226_000_000i64;
    let until = 1_797_227_000_000i64;
    let first = json!({"messages": {"records": message_records(50), "total": 52, "pages": 2}});
    let last = json!({"messages": {"records": message_records(2), "total": 52, "pages": 2}});
    let (url, received) = server(vec![ok(first), ok(last)]);
    let client = client(&url);

    let page_one = client
        .find_messages_window(since, until, 1)
        .await
        .expect("first page");
    assert_eq!(page_one.records.len(), 50);
    assert_eq!(page_one.records[0]["key"]["id"], json!("MSG-0"));
    assert!(page_one.has_more);

    let page_two = client
        .find_messages_window(since, until, 2)
        .await
        .expect("second page");
    assert_eq!(page_two.records.len(), 2);
    assert!(!page_two.has_more);

    let requests = received.lock().unwrap();
    assert_eq!(requests.len(), 2);
    for (index, page) in [1u32, 2].iter().enumerate() {
        assert_eq!(requests[index].method(), "POST");
        assert_eq!(requests[index].path(), "/chat/findMessages/pop-atende");
        assert_eq!(
            requests[index].headers.get("apikey").map(String::as_str),
            Some(KEY)
        );
        assert_eq!(
            requests[index].body_json(),
            json!({
                "where": {"messageTimestamp": {"gte": since, "lte": until}},
                "page": page,
                "offset": 50,
            })
        );
    }
}

#[tokio::test]
async fn find_messages_window_has_more_falls_back_to_the_record_count() {
    let since = 1_797_226_000_000i64;
    let until = 1_797_227_000_000i64;
    let full = json!({"messages": {"records": message_records(50), "total": 51}});
    let empty = json!({"messages": {"records": [], "total": 0, "pages": 0}});
    let (url, _received) = server(vec![ok(full), ok(empty)]);
    let client = client(&url);

    let page = client
        .find_messages_window(since, until, 1)
        .await
        .expect("full page without pages field");
    assert!(page.has_more);

    let page = client
        .find_messages_window(since, until, 1)
        .await
        .expect("empty page");
    assert!(page.records.is_empty());
    assert!(!page.has_more);
}

#[tokio::test]
async fn find_messages_window_rejects_an_invalid_window_without_calling() {
    let (url, received) = server(vec![]);
    let client = client(&url);
    for (since, until, page) in [(0i64, 10i64, 1u32), (10, 9, 1), (1, 10, 0)] {
        let failure = client
            .find_messages_window(since, until, page)
            .await
            .unwrap_err();
        assert!(
            matches!(failure, EvolutionError::InvalidConfiguration(_)),
            "window {since}..{until} page {page}: {failure:?}"
        );
    }
    assert!(received.lock().unwrap().is_empty());
}

#[tokio::test]
async fn find_messages_window_maps_401_and_5xx_to_response_error() {
    let (url, received) = server(vec![
        error(401, "Unauthorized"),
        error(503, "Service Unavailable"),
    ]);
    let client = client(&url);
    let unauthorized = client
        .find_messages_window(1_000, 2_000, 1)
        .await
        .unwrap_err();
    assert!(matches!(
        unauthorized,
        EvolutionError::Response { status: 401, .. }
    ));
    let unavailable = client
        .find_messages_window(1_000, 2_000, 1)
        .await
        .unwrap_err();
    assert!(matches!(
        unavailable,
        EvolutionError::Response { status: 503, .. }
    ));
    assert_eq!(received.lock().unwrap().len(), 2);
}

fn temp_media_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "poph-evolution-{tag}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp media dir");
    dir
}

fn write_media_file(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).expect("media fixture file");
    path
}

fn transfer_client(url: &str, dir: &Path) -> EvolutionClient {
    EvolutionClient::new(
        ConfigEvolution::new(url, "pop-atende", Secret::new(KEY.to_owned()))
            .expect("configuration")
            .with_download_timeout(Duration::from_secs(120))
            .with_retry_delay(Duration::ZERO)
            .with_temp_dir(dir),
    )
    .expect("client")
}

#[derive(Debug)]
struct RawHead {
    _method: String,
    path: String,
    headers: BTreeMap<String, String>,
}

fn read_raw_head(stream: &mut TcpStream) -> RawHead {
    let mut raw = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        let read = stream.read(&mut byte).expect("read header byte");
        assert!(read == 1, "connection closed before the request headers");
        raw.push(byte[0]);
        if raw.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let text = String::from_utf8_lossy(&raw).into_owned();
    let mut lines = text.split("\r\n");
    let request_line = lines.next().unwrap_or_default();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let path = parts.next().unwrap_or_default().to_owned();
    let mut headers = BTreeMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    RawHead {
        _method: method,
        path,
        headers,
    }
}

impl RawHead {
    fn content_length(&self) -> u64 {
        self.headers
            .get("content-length")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0)
    }
}

fn drain_exact(stream: &mut TcpStream, mut remaining: u64) -> u64 {
    let mut buffer = [0u8; 65_536];
    let mut total = 0u64;
    while remaining > 0 {
        let wanted = remaining.min(buffer.len() as u64) as usize;
        match stream.read(&mut buffer[..wanted]) {
            Ok(0) => break,
            Ok(read) => {
                total += read as u64;
                remaining -= read as u64;
            }
            Err(_) => break,
        }
    }
    total
}

fn write_raw_response(stream: &mut TcpStream, status: u16, body: &[u8]) {
    let header = format!(
        "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn spawn_raw_server<F>(handler: F) -> String
where
    F: Fn(TcpStream) + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").expect("raw listener");
    let port = listener.local_addr().expect("raw address").port();
    let handler: Arc<dyn Fn(TcpStream) + Send + Sync> = Arc::new(handler);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                break;
            };
            let handler = Arc::clone(&handler);
            std::thread::spawn(move || handler(stream));
        }
    });
    format!("http://127.0.0.1:{port}")
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn multipart_parts(body: &[u8], boundary: &str) -> (BTreeMap<String, String>, Vec<u8>) {
    let marker = format!("--{boundary}");
    let marker = marker.as_bytes();
    let separator = b"\r\n\r\n";
    let mut fields = BTreeMap::new();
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
        let next_marker = find_bytes(&body[value_start..], b"\r\n")
            .and_then(|_| find_bytes(&body[value_start..], marker))
            .map(|index| value_start + index)
            .unwrap_or(body.len());
        let mut value_end = next_marker;
        if body[value_start..value_end].ends_with(b"\r\n") {
            value_end -= 2;
        }
        let value = &body[value_start..value_end];
        offset = next_marker;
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
            fields.insert(name.to_owned(), String::from_utf8_lossy(value).into_owned());
        }
    }
    (fields, file)
}

fn boundary_of(headers: &BTreeMap<String, String>) -> String {
    let content_type = headers.get("content-type").expect("multipart content type");
    content_type
        .split("boundary=")
        .nth(1)
        .expect("boundary parameter")
        .trim()
        .to_owned()
}

#[test]
fn attachment_timeout_follows_the_size_formula_and_cap() {
    assert_eq!(poph_evolution::TEXT_TIMEOUT, Duration::from_secs(20));
    assert_eq!(
        poph_evolution::attachment_timeout(0),
        Duration::from_secs(120)
    );
    assert_eq!(
        poph_evolution::attachment_timeout(200 * 1024),
        Duration::from_secs(121)
    );
    assert_eq!(
        poph_evolution::attachment_timeout(200 * 1024 + 1),
        Duration::from_secs(122)
    );
    assert_eq!(
        poph_evolution::attachment_timeout(20 * 1024 * 1024),
        Duration::from_secs(223)
    );
    assert_eq!(
        poph_evolution::attachment_timeout(104_857_600),
        Duration::from_secs(600)
    );
    assert_eq!(
        poph_evolution::attachment_timeout(u64::MAX),
        Duration::from_secs(600)
    );
    let config = ConfigEvolution::new(
        "http://127.0.0.1:9",
        "pop-atende",
        Secret::new(KEY.to_owned()),
    )
    .expect("configuration");
    assert_eq!(config.timeout, Duration::from_secs(20));
    assert_eq!(config.attachment_timeout, None);
}

#[test]
fn outbound_media_type_follows_the_audio_rules() {
    use poph_evolution::OutboundMediaType::{Audio, Document, Image};
    let cases = [
        ("audio/mpeg", "song.mp3", Audio),
        ("audio/mp3", "song.mp3", Audio),
        ("application/octet-stream", "song.mp3", Audio),
        ("audio/mp4", "note.m4a", Audio),
        ("audio/x-m4a", "note.m4a", Audio),
        ("audio/aac", "note.aac", Audio),
        ("audio/amr", "note.amr", Audio),
        ("audio/amr-wb", "note.amr", Audio),
        ("audio/ogg; codecs=opus", "voice.ogg", Audio),
        ("audio/opus", "clip.opus", Audio),
        ("audio/wav", "recording.wav", Document),
        ("audio/x-wav", "recording.wav", Document),
        ("audio/flac", "recording.flac", Document),
        ("audio/x-flac", "recording.flac", Document),
        ("audio/aiff", "recording.aiff", Document),
        ("audio/x-aiff", "recording.aif", Document),
        ("audio/wav", "wrong.mp3", Document),
        ("application/octet-stream", "recording.wav", Document),
        ("image/png", "photo.png", Image),
        ("image/jpeg", "photo.jpg", Image),
        ("application/pdf", "document.pdf", Document),
        ("text/plain", "notes.txt", Document),
    ];
    for (mime, name, expected) in cases {
        assert_eq!(
            poph_evolution::outbound_media_type(mime, name),
            expected,
            "{mime} {name}"
        );
    }
}

#[tokio::test]
async fn multipart_upload_sends_media_by_kind_and_streams_from_disk() {
    let dir = temp_media_dir("multipart");
    let cases: [(&str, &str, &[u8], &str); 7] = [
        ("audio/mpeg", "song.mp3", b"ID3fake-mp3-bytes", "audio"),
        ("audio/mp4", "note.m4a", b"fake-m4a-bytes", "audio"),
        (
            "audio/ogg; codecs=opus",
            "voice.ogg",
            b"OggSfake-ogg",
            "audio",
        ),
        ("audio/wav", "recording.wav", b"RIFFfake-wav", "document"),
        ("image/png", "photo.png", b"\x89PNGfake-png", "image"),
        ("application/pdf", "quote.pdf", b"%PDF-1.4 fake", "document"),
        (
            "application/zip",
            "package.zip",
            b"PK\x03\x04fake",
            "document",
        ),
    ];
    let steps: Vec<Script> = cases
        .iter()
        .map(|_| ok(json!({"key": {"id": "ID-MULTI"}})))
        .collect();
    let (url, received) = server(steps);
    let client = transfer_client(&url, &dir);
    for (index, (mime, name, bytes, _expected_type)) in cases.iter().enumerate() {
        let path = write_media_file(&dir, &format!("{index}-{name}"), bytes);
        let caption = if index == 0 {
            Some("listen to this")
        } else {
            None
        };
        let id = client
            .send_media_file("5511999999999", &path, mime, name, caption)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error:?}"));
        assert_eq!(id.as_deref(), Some("ID-MULTI"), "{name}");
    }
    let requests = received.lock().unwrap().clone();
    assert_eq!(requests.len(), cases.len());
    for (request, (mime, name, bytes, expected_type)) in requests.iter().zip(cases.iter()) {
        assert_eq!(request.method(), "POST", "{name}");
        assert_eq!(request.path(), "/message/sendMedia/pop-atende", "{name}");
        assert_eq!(
            request.headers.get("apikey").map(String::as_str),
            Some(KEY),
            "{name}"
        );
        assert!(
            request
                .headers
                .get("content-type")
                .is_some_and(|value| value.starts_with("multipart/form-data; boundary=")),
            "{name}: {:?}",
            request.headers
        );
        assert_eq!(
            request
                .headers
                .get("content-length")
                .and_then(|value| value.parse::<usize>().ok()),
            Some(request.raw_body.len()),
            "{name}"
        );
        let boundary = boundary_of(&request.headers);
        let (fields, file) = multipart_parts(&request.raw_body, &boundary);
        assert_eq!(
            fields.get("number").map(String::as_str),
            Some("5511999999999"),
            "{name}"
        );
        assert_eq!(
            fields.get("mediatype").map(String::as_str),
            Some(*expected_type),
            "{name}"
        );
        assert_eq!(
            fields.get("mimetype").map(String::as_str),
            Some(*mime),
            "{name}"
        );
        assert_eq!(
            fields.get("fileName").map(String::as_str),
            Some(*name),
            "{name}"
        );
        assert_eq!(file.as_slice(), *bytes, "{name}");
        assert!(!fields.contains_key("ptt"), "{name}");
        assert!(!fields.contains_key("media"), "{name}");
    }
    let first = multipart_parts(&requests[0].raw_body, &boundary_of(&requests[0].headers));
    assert_eq!(
        first.0.get("caption").map(String::as_str),
        Some("listen to this")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn multipart_upload_refuses_missing_empty_and_oversized_files_before_sending() {
    let dir = temp_media_dir("multipart-refuse");
    let (url, received) = server(vec![]);
    let client = transfer_client(&url, &dir);
    let missing = client
        .send_media_file(
            "5511999999999",
            &dir.join("missing.pdf"),
            "application/pdf",
            "missing.pdf",
            None,
        )
        .await
        .expect_err("missing file");
    assert!(matches!(
        missing,
        poph_evolution::TransferError::Evolution(EvolutionError::BlobUnreadable { .. })
    ));
    let empty = write_media_file(&dir, "empty.pdf", b"");
    let error = client
        .send_media_file(
            "5511999999999",
            &empty,
            "application/pdf",
            "empty.pdf",
            None,
        )
        .await
        .expect_err("empty file");
    assert!(matches!(
        error,
        poph_evolution::TransferError::Evolution(EvolutionError::InvalidConfiguration(_))
    ));
    let oversized = write_media_file(&dir, "large.pdf", &vec![b'x'; 4097]);
    let error = client
        .send_media_file_with_cap(
            "5511999999999",
            &oversized,
            "application/pdf",
            "large.pdf",
            None,
            4096,
        )
        .await
        .expect_err("above cap");
    assert!(matches!(
        error,
        poph_evolution::TransferError::Evolution(EvolutionError::AttachmentTooLarge {
            bytes: 4097,
            cap: 4096
        })
    ));
    assert!(received.lock().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn multipart_upload_timeout_after_start_returns_unknown_outcome() {
    let dir = temp_media_dir("unknown-outcome");
    let path = write_media_file(&dir, "note.mp3", &vec![b'a'; 32_768]);
    let url = spawn_raw_server(|mut stream| {
        let head = read_raw_head(&mut stream);
        let _ = drain_exact(&mut stream, head.content_length());
        std::thread::sleep(Duration::from_millis(800));
    });
    let client = EvolutionClient::new(
        ConfigEvolution::new(&url, "pop-atende", Secret::new(KEY.to_owned()))
            .expect("configuration")
            .with_attachment_timeout(Duration::from_millis(150))
            .with_retry_delay(Duration::ZERO)
            .with_temp_dir(&dir),
    )
    .expect("client");
    let error = client
        .send_media_file("5511999999999", &path, "audio/mpeg", "note.mp3", None)
        .await
        .expect_err("the send stalls after starting");
    assert!(
        matches!(error, poph_evolution::TransferError::UnknownOutcome { .. }),
        "{error:?}"
    );
    assert!(error.is_unknown_outcome());
    assert!(!error.is_transient());
    assert!(matches!(
        error.to_integration("enviar_arquivo"),
        IntegrationError::Refused {
            code,
            transient: false,
            ..
        } if code == "unknown_outcome"
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn upload_failure_before_start_stays_a_recoverable_network_error() {
    let dir = temp_media_dir("before-start");
    let path = write_media_file(&dir, "note.mp3", b"ID3tiny");
    let port = {
        let listener = TcpListener::bind("127.0.0.1:0").expect("free port");
        listener.local_addr().expect("address").port()
    };
    let client = EvolutionClient::new(
        ConfigEvolution::new(
            format!("http://127.0.0.1:{port}"),
            "pop-atende",
            Secret::new(KEY.to_owned()),
        )
        .expect("configuration")
        .with_attachment_timeout(Duration::from_millis(150))
        .with_retry_delay(Duration::ZERO)
        .with_temp_dir(&dir),
    )
    .expect("client");
    let error = client
        .send_media_file("5511999999999", &path, "audio/mpeg", "note.mp3", None)
        .await
        .expect_err("no server");
    assert!(!error.is_unknown_outcome(), "{error:?}");
    assert!(matches!(
        error,
        poph_evolution::TransferError::Evolution(EvolutionError::Network(_))
    ));
    assert!(error.is_transient());
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn streaming_download_writes_a_temp_file_and_cleans_it_on_drop() {
    let dir = temp_media_dir("download-file");
    let content = b"downloaded-media-bytes";
    let encoded = encoded(content);
    let (url, received) = server(vec![
        ok(json!({
            "base64": encoded,
            "mimetype": "application/pdf",
            "fileName": "quote.pdf",
        })),
        ok(json!({
            "data": {
                "base64": format!("data:application/pdf;base64,{encoded}"),
                "mimetype": "application/pdf",
                "fileName": "wrapped.pdf",
            }
        })),
    ]);
    let client = transfer_client(&url, &dir);
    let data = json!({"key": {"id": "MSG-FILE-1"}, "message": {"documentMessage": {"mimetype": "application/pdf"}}});
    let downloaded = client
        .download_message_file(
            "MSG-FILE-1",
            &data,
            Some(content.len() as u64),
            ATTACHMENT_CAP,
        )
        .await
        .expect("download");
    assert_eq!(downloaded.mime, "application/pdf");
    assert_eq!(downloaded.name.as_deref(), Some("quote.pdf"));
    assert_eq!(downloaded.size_bytes, content.len() as u64);
    assert_eq!(downloaded.message_id, "MSG-FILE-1");
    let path = downloaded.path().to_path_buf();
    assert_eq!(std::fs::read(&path).expect("downloaded bytes"), content);
    drop(downloaded);
    assert!(!path.exists(), "the temporary file is removed on drop");

    let wrapped = client
        .download_message_file("MSG-FILE-1", &data, None, ATTACHMENT_CAP)
        .await
        .expect("wrapped download");
    assert_eq!(wrapped.name.as_deref(), Some("wrapped.pdf"));
    assert_eq!(
        std::fs::read(wrapped.path()).expect("wrapped bytes"),
        content
    );
    let kept = wrapped.into_path();
    assert_eq!(std::fs::read(&kept).expect("kept bytes"), content);
    std::fs::remove_file(&kept).expect("remove kept");
    let requests = received.lock().unwrap();
    assert_eq!(
        requests[0].path(),
        "/chat/getBase64FromMediaMessage/pop-atende"
    );
    assert_eq!(
        requests[0].body_json()["message"]["key"]["id"],
        "MSG-FILE-1"
    );
    assert_eq!(
        requests[0].headers.get("apikey").map(String::as_str),
        Some(KEY)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn download_rejects_malformed_truncated_and_oversized_responses() {
    let dir = temp_media_dir("download-errors");
    let data = json!({"key": {"id": "MSG-ERR-1"}, "message": {}});
    let malformed_cases: [(&str, &str); 5] = [
        ("{\"base64\":", "truncated json"),
        ("[1, 2, 3]", "not an object"),
        ("{\"base64\": \"%%%\"}", "invalid base64"),
        ("{\"base64\": \"YWJ\"}", "truncated base64"),
        ("{\"unexpected\": true}", "missing base64"),
    ];
    for (body, label) in malformed_cases {
        let (url, _) = server(vec![Script {
            code: 200,
            body: body.to_owned(),
        }]);
        let client = transfer_client(&url, &dir);
        let error = client
            .download_message_file("MSG-ERR-1", &data, None, ATTACHMENT_CAP)
            .await
            .expect_err(label);
        assert!(
            matches!(
                error,
                poph_evolution::TransferError::Evolution(EvolutionError::InvalidResponse(_))
            ),
            "{label}: {error:?}"
        );
        assert!(
            std::fs::read_dir(&dir).expect("dir").next().is_none(),
            "{label}"
        );
    }

    let truncated_url = spawn_raw_server(|mut stream| {
        let head = read_raw_head(&mut stream);
        let _ = drain_exact(&mut stream, head.content_length());
        let partial = b"HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: 100\r\nConnection: close\r\n\r\n{\"base64\":\"aGk=";
        let _ = stream.write_all(partial);
        let _ = stream.flush();
    });
    let client = transfer_client(&truncated_url, &dir);
    let error = client
        .download_message_file("MSG-ERR-1", &data, None, ATTACHMENT_CAP)
        .await
        .expect_err("truncated transport");
    assert!(
        matches!(
            error,
            poph_evolution::TransferError::Evolution(EvolutionError::Network(_))
        ),
        "{error:?}"
    );
    assert!(std::fs::read_dir(&dir).expect("dir").next().is_none());

    let (url, _) = server(vec![ok(json!({"base64": encoded(b"12345")}))]);
    let client = transfer_client(&url, &dir);
    let error = client
        .download_message_file("MSG-ERR-1", &data, None, 4)
        .await
        .expect_err("above decoded cap");
    assert!(matches!(
        error,
        poph_evolution::TransferError::Evolution(EvolutionError::AttachmentTooLarge {
            bytes: 5,
            cap: 4
        })
    ));

    let oversized_body = format!("{{\"base64\":\"{}\"}}", "YWFh".repeat(300_000));
    let (url, _) = server(vec![Script {
        code: 200,
        body: oversized_body,
    }]);
    let client = transfer_client(&url, &dir);
    let error = client
        .download_message_file("MSG-ERR-1", &data, None, 4)
        .await
        .expect_err("above raw cap");
    assert!(matches!(
        error,
        poph_evolution::TransferError::Evolution(EvolutionError::ResponseTooLarge { .. })
    ));
    assert!(std::fs::read_dir(&dir).expect("dir").next().is_none());

    let (url, received) = server(vec![ok(json!({"base64": encoded(b"ok")}))]);
    let client = transfer_client(&url, &dir);
    let error = client
        .download_message_file("MSG-OTHER", &data, None, ATTACHMENT_CAP)
        .await
        .expect_err("id mismatch");
    assert!(matches!(
        error,
        poph_evolution::TransferError::Evolution(EvolutionError::InvalidResponse(_))
    ));
    assert!(received.lock().unwrap().is_empty());

    let (url, _) = server(vec![ok(json!({"base64": encoded(b"ok")}))]);
    let client = transfer_client(&url, &dir);
    let error = client
        .download_message_file("MSG-ERR-1", &data, Some(10), 4)
        .await
        .expect_err("declared above cap");
    assert!(matches!(
        error,
        poph_evolution::TransferError::Evolution(EvolutionError::AttachmentTooLarge {
            bytes: 10,
            cap: 4
        })
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn streaming_download_retries_transient_failures() {
    let dir = temp_media_dir("download-retry");
    let content = b"retried-media";
    let (url, received) = server(vec![
        error(500, "instability"),
        ok(json!({
            "base64": encoded(content),
            "mimetype": "image/png",
        })),
    ]);
    let client = transfer_client(&url, &dir);
    let data = json!({"key": {"id": "MSG-RETRY-1"}, "message": {}});
    let downloaded = client
        .download_message_file("MSG-RETRY-1", &data, None, ATTACHMENT_CAP)
        .await
        .expect("retried download");
    assert_eq!(downloaded.mime, "image/png");
    assert_eq!(std::fs::read(downloaded.path()).expect("bytes"), content);
    assert_eq!(received.lock().unwrap().len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn two_large_transfers_never_overlap_even_across_directions() {
    let dir = temp_media_dir("large-gate");
    let download_started = Arc::new(tokio::sync::Notify::new());
    let events: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(Vec::new()));
    let (download_notify, events_handler) = (Arc::clone(&download_started), Arc::clone(&events));
    let url = spawn_raw_server(move |mut stream| {
        let head = read_raw_head(&mut stream);
        let _ = drain_exact(&mut stream, head.content_length());
        if head.path.starts_with("/chat/getBase64FromMediaMessage/") {
            events_handler.lock().unwrap().push("download_start");
            download_notify.notify_one();
            std::thread::sleep(Duration::from_millis(250));
            events_handler.lock().unwrap().push("download_end");
            write_raw_response(
                &mut stream,
                201,
                br#"{"base64":"aGk=","mimetype":"application/pdf"}"#,
            );
        } else {
            events_handler.lock().unwrap().push("upload_start");
            events_handler.lock().unwrap().push("upload_end");
            write_raw_response(&mut stream, 201, br#"{"key":{"id":"UP-1"}}"#);
        }
    });
    let client = transfer_client(&url, &dir);
    let size = poph_evolution::LARGE_TRANSFER_BYTES + 1;
    let upload_path = dir.join("large-upload.bin");
    let file = std::fs::File::create(&upload_path).expect("large file");
    file.set_len(size).expect("sparse large file");
    drop(file);
    let download_client = client.clone();
    let download = tokio::spawn(async move {
        let data = json!({"key": {"id": "MSG-LARGE-DL"}, "message": {}});
        download_client
            .download_message_file(
                "MSG-LARGE-DL",
                &data,
                Some(poph_evolution::LARGE_TRANSFER_BYTES + 1),
                poph_evolution::LARGE_TRANSFER_BYTES + 100,
            )
            .await
    });
    tokio::time::timeout(Duration::from_secs(2), download_started.notified())
        .await
        .expect("the download reached the server");
    let upload_client = client.clone();
    let upload_path_for_task = upload_path.clone();
    let upload = tokio::spawn(async move {
        upload_client
            .send_media_file_with_cap(
                "5511999999999",
                &upload_path_for_task,
                "application/octet-stream",
                "large-upload.bin",
                None,
                poph_evolution::LARGE_TRANSFER_BYTES + 100,
            )
            .await
    });
    let downloaded = tokio::time::timeout(Duration::from_secs(20), download)
        .await
        .expect("download finished")
        .expect("download task")
        .expect("download succeeded");
    assert_eq!(downloaded.size_bytes, 2);
    let uploaded = tokio::time::timeout(Duration::from_secs(20), upload)
        .await
        .expect("upload finished")
        .expect("upload task")
        .expect("upload succeeded");
    assert_eq!(uploaded.as_deref(), Some("UP-1"));
    let recorded = events.lock().unwrap().clone();
    assert_eq!(recorded.len(), 4, "{recorded:?}");
    let download_end = recorded
        .iter()
        .position(|event| *event == "download_end")
        .expect("download end");
    let upload_start = recorded
        .iter()
        .position(|event| *event == "upload_start")
        .expect("upload start");
    assert!(
        upload_start > download_end,
        "the large upload started while the large download was in flight: {recorded:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn up_to_four_small_transfers_run_in_parallel_per_server() {
    let dir = temp_media_dir("small-gate");
    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let release = Arc::new(AtomicBool::new(false));
    let (active_handler, peak_handler, release_handler) =
        (Arc::clone(&active), Arc::clone(&peak), Arc::clone(&release));
    let url = spawn_raw_server(move |mut stream| {
        let head = read_raw_head(&mut stream);
        let _ = drain_exact(&mut stream, head.content_length());
        let now = active_handler.fetch_add(1, AtomicOrdering::SeqCst) + 1;
        peak_handler.fetch_max(now, AtomicOrdering::SeqCst);
        while !release_handler.load(AtomicOrdering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        active_handler.fetch_sub(1, AtomicOrdering::SeqCst);
        write_raw_response(
            &mut stream,
            201,
            br#"{"base64":"aGk=","mimetype":"image/png"}"#,
        );
    });
    let client = transfer_client(&url, &dir);
    let tasks: Vec<_> = (0..5)
        .map(|index| {
            let client = client.clone();
            tokio::spawn(async move {
                let message_id = format!("MSG-SMALL-{index}");
                let data = json!({"key": {"id": message_id}, "message": {}});
                client
                    .download_message_file(&message_id, &data, Some(1024), 4096)
                    .await
            })
        })
        .collect();
    let start = std::time::Instant::now();
    while active.load(AtomicOrdering::SeqCst) < 4 {
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "only {} small transfers ran in parallel",
            active.load(AtomicOrdering::SeqCst)
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(active.load(AtomicOrdering::SeqCst), 4);
    assert_eq!(peak.load(AtomicOrdering::SeqCst), 4);
    release.store(true, AtomicOrdering::SeqCst);
    for task in tasks {
        let downloaded = tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .expect("small transfer finished")
            .expect("small transfer task")
            .expect("small transfer succeeded");
        assert_eq!(downloaded.size_bytes, 2);
    }
    assert_eq!(peak.load(AtomicOrdering::SeqCst), 4);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn text_send_keeps_the_twenty_second_timeout() {
    let (url, received) = slow_server(1);
    let client = EvolutionClient::new(
        ConfigEvolution::new(&url, "pop-atende", Secret::new(KEY.to_owned()))
            .expect("configuration")
            .with_timeout(Duration::from_millis(80))
            .with_retries(0),
    )
    .expect("client");
    let error = client
        .send_text("5511999999999", "hi")
        .await
        .expect_err("text times out with the text timeout");
    assert!(
        matches!(error, EvolutionError::Network(ref reason) if reason == "timed out"),
        "{error:?}"
    );
    assert_eq!(received.lock().unwrap().len(), 1);
}

fn peak_rss_kb() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmHWM:") {
            return rest
                .split_whitespace()
                .next()
                .and_then(|value| value.parse::<u64>().ok());
        }
    }
    None
}

fn stream_download_response(mut stream: TcpStream, size: u64) {
    let prefix =
        b"{\"mimetype\":\"application/octet-stream\",\"fileName\":\"big.bin\",\"base64\":\"";
    let suffix = b"\"}";
    let triples = size / 3;
    let remainder = size % 3;
    let encoded_length = triples * 4 + if remainder == 0 { 0 } else { 4 };
    let total = prefix.len() as u64 + encoded_length + suffix.len() as u64;
    let header = format!(
        "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(header.as_bytes()).is_err() || stream.write_all(prefix).is_err() {
        return;
    }
    let mut batch = Vec::with_capacity(65_536);
    for _ in 0..16_384 {
        batch.extend_from_slice(b"YWFh");
    }
    let mut remaining_quads = triples;
    while remaining_quads >= 16_384 {
        if stream.write_all(&batch).is_err() {
            return;
        }
        remaining_quads -= 16_384;
    }
    let mut tail = Vec::with_capacity(remaining_quads as usize * 4 + 4);
    for _ in 0..remaining_quads {
        tail.extend_from_slice(b"YWFh");
    }
    match remainder {
        1 => tail.extend_from_slice(b"YQ=="),
        2 => tail.extend_from_slice(b"YWE="),
        _ => {}
    }
    if stream.write_all(&tail).is_err() || stream.write_all(suffix).is_err() {
        return;
    }
    let _ = stream.flush();
}

#[tokio::test]
async fn hundred_megabyte_download_and_upload_stay_below_the_memory_budget() {
    const SIZE: u64 = 104_857_600;
    let dir = temp_media_dir("hundred-megabyte");
    let upload_observed = Arc::new(Mutex::new((0u64, 0u64, String::new())));
    let observed_handler = Arc::clone(&upload_observed);
    let url = spawn_raw_server(move |mut stream| {
        let head = read_raw_head(&mut stream);
        let length = head.content_length();
        if head.path.starts_with("/chat/getBase64FromMediaMessage/") {
            let _ = drain_exact(&mut stream, length);
            stream_download_response(stream, SIZE);
        } else {
            let mut prefix = Vec::new();
            let mut remaining = length;
            let mut buffer = [0u8; 65_536];
            while remaining > 0 {
                let wanted = remaining.min(buffer.len() as u64) as usize;
                match stream.read(&mut buffer[..wanted]) {
                    Ok(0) => break,
                    Ok(read) => {
                        if prefix.len() < 1024 {
                            let take = (1024 - prefix.len()).min(read);
                            prefix.extend_from_slice(&buffer[..take]);
                        }
                        remaining -= read as u64;
                    }
                    Err(_) => break,
                }
            }
            let read_bytes = length - remaining;
            let content_type = head
                .headers
                .get("content-type")
                .cloned()
                .unwrap_or_default();
            *observed_handler.lock().unwrap() = (
                length,
                read_bytes,
                format!("{content_type} {}", String::from_utf8_lossy(&prefix)),
            );
            write_raw_response(&mut stream, 201, br#"{"key":{"id":"BIG-UP-1"}}"#);
        }
    });
    let client = transfer_client(&url, &dir);
    let data = json!({"key": {"id": "MSG-BIG-DL"}, "message": {}});
    let downloaded = client
        .download_message_file("MSG-BIG-DL", &data, Some(SIZE), SIZE)
        .await
        .expect("100 MiB download");
    assert_eq!(downloaded.size_bytes, SIZE);
    let path = downloaded.into_path();
    assert_eq!(
        std::fs::metadata(&path).expect("downloaded file").len(),
        SIZE
    );
    let mut file = std::fs::File::open(&path).expect("open downloaded");
    let mut buffer = [0u8; 65_536];
    let mut total_read = 0u64;
    loop {
        let read = file.read(&mut buffer).expect("read downloaded");
        if read == 0 {
            break;
        }
        assert!(buffer[..read].iter().all(|byte| *byte == b'a'));
        total_read += read as u64;
    }
    assert_eq!(total_read, SIZE);
    drop(file);
    let uploaded = client
        .send_media_file_with_cap(
            "5511999999999",
            &path,
            "application/octet-stream",
            "big.bin",
            None,
            SIZE,
        )
        .await
        .expect("100 MiB upload");
    assert_eq!(uploaded.as_deref(), Some("BIG-UP-1"));
    let (length, read_bytes, observed) = upload_observed.lock().unwrap().clone();
    assert_eq!(length, read_bytes, "the fake server read the whole body");
    assert!(length > SIZE, "multipart overhead is present");
    assert!(observed.contains("multipart/form-data"), "{observed}");
    assert!(observed.contains("name=\"mediatype\""), "{observed}");
    assert!(observed.contains("document"), "{observed}");
    assert!(observed.contains("name=\"file\""), "{observed}");
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir_all(&dir);
    if let Some(peak) = peak_rss_kb() {
        println!("hundred_megabyte_peak_rss_kb={peak}");
        assert!(peak < 150 * 1024, "the process peak RSS was {peak} kB");
    }
}
