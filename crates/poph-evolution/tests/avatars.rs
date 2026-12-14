use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use poph_evolution::avatar::{CdnPolicy, download_with_base};
use poph_evolution::{
    AVATAR_DOWNLOAD_TIMEOUT, AvatarError, ConfigEvolution, EvolutionClient, EvolutionError,
    MAX_AVATAR_BYTES, MAX_AVATAR_DIMENSION, download, oe_expired, validate,
};
use poph_types::{BaseMetrics, Registry, Secret};
use serde_json::{Value, json};

const EVOLUTION_KEY: &str = "evolution-key-avatar-tests";
const INSTANCE: &str = "pop-atende";
const PHONE_JID: &str = "5511000000000@s.whatsapp.net";
const OTHER_JID: &str = "5511000000001@s.whatsapp.net";
const LID_JID: &str = "100000000000001@lid";
const GROUP_JID: &str = "120363000000000000@g.us";
const CDN_HOST: &str = "pps.whatsapp.net";
const NOW: u64 = 1_800_000_000;
const FUTURE_OE: u64 = NOW + 86_400;
const CDN_MARKER: &str = "signature-marker-not-real";

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/avatars")
        .join(name);
    std::fs::read(path).expect("avatar fixture")
}

#[derive(Clone, Debug)]
struct CapturedRequest {
    method: String,
    target: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

impl CapturedRequest {
    fn path(&self) -> &str {
        self.target.split('?').next().unwrap_or_default()
    }

    fn body_text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

type Handler = Arc<dyn Fn(&CapturedRequest, &mut TcpStream) + Send + Sync>;

struct FakeServer {
    base: String,
    requests: Arc<Mutex<Vec<CapturedRequest>>>,
}

impl FakeServer {
    fn start(handler: Handler) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("ephemeral port");
        let port = listener.local_addr().expect("local address").port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&requests);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    return;
                };
                let request = read_request(&stream);
                if let Ok(mut guard) = captured.lock() {
                    guard.push(request.clone());
                }
                handler(&request, &mut stream);
                let _ = stream.flush();
            }
        });
        Self {
            base: format!("http://127.0.0.1:{port}"),
            requests,
        }
    }

    fn requests(&self) -> Vec<CapturedRequest> {
        self.requests.lock().expect("requests").clone()
    }

    fn count(&self) -> usize {
        self.requests.lock().expect("requests").len()
    }
}

fn read_request(flow: &TcpStream) -> CapturedRequest {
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
    let mut parts = request_line.split_whitespace();
    CapturedRequest {
        method: parts.next().unwrap_or_default().to_owned(),
        target: parts.next().unwrap_or_default().to_owned(),
        headers,
        body,
    }
}

fn respond(
    stream: &mut TcpStream,
    status: u16,
    headers: &[(&str, &str)],
    body: &[u8],
) -> std::io::Result<()> {
    let mut head = format!("HTTP/1.1 {status} STATUS\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    ));
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn evolution_server(
    handler: impl Fn(&CapturedRequest) -> (u16, Value) + Send + Sync + 'static,
) -> FakeServer {
    FakeServer::start(Arc::new(move |request, stream| {
        let (status, body) = handler(request);
        let text = body.to_string();
        let _ = respond(
            stream,
            status,
            &[("Content-Type", "application/json")],
            text.as_bytes(),
        );
    }))
}

fn evolution_client(server: &FakeServer, timeout: Duration) -> EvolutionClient {
    EvolutionClient::new(
        ConfigEvolution::new(
            &server.base,
            INSTANCE,
            Secret::new(EVOLUTION_KEY.to_owned()),
        )
        .expect("valid evolution configuration")
        .with_timeout(timeout),
    )
    .expect("evolution client")
}

fn default_policy() -> CdnPolicy {
    CdnPolicy {
        hosts: vec![CDN_HOST.to_owned()],
        require_https: true,
    }
}

fn cdn_url(path: &str) -> String {
    format!("https://{CDN_HOST}{path}?oe={FUTURE_OE:x}&sig={CDN_MARKER}")
}

#[tokio::test]
async fn find_contact_picture_sends_exact_where_body_for_phone_lid_and_group() {
    let server = evolution_server(|request| {
        let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
        let jid = body["where"]["remoteJid"].as_str().unwrap_or_default();
        (
            200,
            json!([{"remoteJid": jid, "profilePicUrl": "https://pps.whatsapp.net/stored?oe=1"}]),
        )
    });
    let client = evolution_client(&server, Duration::from_secs(5));
    for jid in [PHONE_JID, LID_JID, GROUP_JID] {
        let found = client
            .find_contact_picture(jid)
            .await
            .expect("contact lookup succeeds");
        assert_eq!(
            found.as_deref(),
            Some("https://pps.whatsapp.net/stored?oe=1")
        );
    }
    let requests = server.requests();
    assert_eq!(requests.len(), 3);
    for (request, jid) in requests.iter().zip([PHONE_JID, LID_JID, GROUP_JID]) {
        assert_eq!(request.method, "POST");
        assert_eq!(request.path(), "/chat/findContacts/pop-atende");
        assert_eq!(
            request.headers.get("apikey").map(String::as_str),
            Some(EVOLUTION_KEY)
        );
        let expected = format!(r#"{{"where":{{"remoteJid":"{jid}"}}}}"#);
        assert_eq!(request.body_text(), expected);
        let body: Value = serde_json::from_str(&request.body_text()).expect("JSON body");
        assert_eq!(body, json!({"where": {"remoteJid": jid}}));
        assert!(body.get("where").is_some());
    }
}

#[tokio::test]
async fn find_contact_picture_returns_only_the_row_matching_the_argument() {
    let server = evolution_server(|_| {
        (
            200,
            json!([
                {"remoteJid": OTHER_JID, "profilePicUrl": "https://pps.whatsapp.net/other?oe=1"},
                {"remoteJid": PHONE_JID, "profilePicUrl": "https://pps.whatsapp.net/match?oe=2"},
            ]),
        )
    });
    let client = evolution_client(&server, Duration::from_secs(5));
    let found = client
        .find_contact_picture(PHONE_JID)
        .await
        .expect("contact lookup succeeds");
    assert_eq!(
        found.as_deref(),
        Some("https://pps.whatsapp.net/match?oe=2")
    );
    assert_eq!(server.count(), 1);
}

#[tokio::test]
async fn profile_picture_url_sends_exact_number_body_for_phone_lid_and_group() {
    let server = evolution_server(|request| {
        let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
        let jid = body["number"].as_str().unwrap_or_default();
        (
            200,
            json!({"wuid": jid, "profilePictureUrl": "https://pps.whatsapp.net/live?oe=1"}),
        )
    });
    let client = evolution_client(&server, Duration::from_secs(5));
    for jid in [PHONE_JID, LID_JID, GROUP_JID] {
        let found = client
            .profile_picture_url(jid)
            .await
            .expect("profile lookup succeeds");
        assert_eq!(found.as_deref(), Some("https://pps.whatsapp.net/live?oe=1"));
    }
    let requests = server.requests();
    assert_eq!(requests.len(), 3);
    for (request, jid) in requests.iter().zip([PHONE_JID, LID_JID, GROUP_JID]) {
        assert_eq!(request.method, "POST");
        assert_eq!(request.path(), "/chat/fetchProfilePictureUrl/pop-atende");
        assert_eq!(
            request.headers.get("apikey").map(String::as_str),
            Some(EVOLUTION_KEY)
        );
        assert_eq!(request.body_text(), format!(r#"{{"number":"{jid}"}}"#));
        let body: Value = serde_json::from_str(&request.body_text()).expect("JSON body");
        assert_eq!(body, json!({"number": jid}));
    }
}

#[tokio::test]
async fn picture_lookups_refuse_empty_and_non_jid_without_any_call() {
    let server = evolution_server(|_| (200, json!([])));
    let registration = Registry::new();
    let metrics = BaseMetrics::register(&registration).expect("metrics");
    let client = EvolutionClient::new(
        ConfigEvolution::new(
            &server.base,
            INSTANCE,
            Secret::new(EVOLUTION_KEY.to_owned()),
        )
        .expect("valid evolution configuration")
        .with_metrics(metrics.clone()),
    )
    .expect("evolution client");
    let invalid = [
        "",
        "   ",
        "5511000000000",
        "not-a-jid",
        "@lid",
        "5511000000000@",
        "5511000000000@@s.whatsapp.net",
        "5511000000000@example.com",
        "abc@s.whatsapp.net",
        "5511000000000@s.whatsapp.net ",
        "https://pps.whatsapp.net/picture",
    ];
    for jid in invalid {
        let contact = client
            .find_contact_picture(jid)
            .await
            .expect_err("invalid JID is refused");
        let profile = client
            .profile_picture_url(jid)
            .await
            .expect_err("invalid JID is refused");
        for error in [contact, profile] {
            assert!(matches!(error, EvolutionError::InvalidConfiguration(_)));
            let text = format!("{error} {error:?}");
            if !jid.trim().is_empty() {
                assert!(!text.contains(jid));
            }
            assert!(!text.contains("whatsapp.net"));
        }
    }
    assert_eq!(server.count(), 0);
    assert_eq!(metrics.evolution_calls.value(), 0);
    assert_eq!(metrics.evolution_errors.value(), 0);
}

#[tokio::test]
async fn find_contact_picture_returns_none_for_null_missing_empty_or_unmatched() {
    let server = evolution_server(|request| {
        let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
        let jid = body["where"]["remoteJid"].as_str().unwrap_or_default();
        let rows = match jid {
            "5511000000000@s.whatsapp.net" => json!([{"remoteJid": jid, "profilePicUrl": null}]),
            "5511000000001@s.whatsapp.net" => json!([{"remoteJid": jid}]),
            "100000000000001@lid" => json!([{"remoteJid": jid, "profilePicUrl": ""}]),
            "120363000000000000@g.us" => json!([{
                "remoteJid": OTHER_JID,
                "profilePicUrl": "https://pps.whatsapp.net/other?oe=1",
            }]),
            _ => json!([]),
        };
        (200, rows)
    });
    let client = evolution_client(&server, Duration::from_secs(5));
    for jid in [PHONE_JID, OTHER_JID, LID_JID, GROUP_JID] {
        let found = client
            .find_contact_picture(jid)
            .await
            .expect("contact lookup succeeds");
        assert_eq!(found, None);
    }
    assert_eq!(server.count(), 4);
}

#[tokio::test]
async fn profile_picture_url_returns_none_for_null_empty_or_missing() {
    let server = evolution_server(|request| {
        let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
        let jid = body["number"].as_str().unwrap_or_default();
        let response = match jid {
            "5511000000000@s.whatsapp.net" => json!({"wuid": jid, "profilePictureUrl": null}),
            "5511000000001@s.whatsapp.net" => json!({"wuid": jid, "profilePictureUrl": ""}),
            "100000000000001@lid" => json!({"wuid": jid}),
            "120363000000000000@g.us" => json!({"wuid": jid, "profilePictureUrl": "   "}),
            _ => json!({}),
        };
        (200, response)
    });
    let client = evolution_client(&server, Duration::from_secs(5));
    for jid in [PHONE_JID, OTHER_JID, LID_JID, GROUP_JID] {
        let found = client
            .profile_picture_url(jid)
            .await
            .expect("profile lookup succeeds");
        assert_eq!(found, None);
    }
    assert_eq!(server.count(), 4);
}

#[tokio::test]
async fn picture_lookups_never_retry_transient_errors() {
    let server = evolution_server(|_| (503, json!({"message": "unavailable"})));
    let client = evolution_client(&server, Duration::from_secs(5));
    let contact = client
        .find_contact_picture(PHONE_JID)
        .await
        .expect_err("HTTP 503 propagates");
    assert_eq!(server.count(), 1);
    let profile = client
        .profile_picture_url(PHONE_JID)
        .await
        .expect_err("HTTP 503 propagates");
    assert_eq!(server.count(), 2);
    assert!(matches!(
        contact,
        EvolutionError::Response { status: 503, .. }
    ));
    assert!(matches!(
        profile,
        EvolutionError::Response { status: 503, .. }
    ));
}

#[tokio::test]
async fn picture_lookup_http_errors_propagate_without_leaking_identifiers_or_urls() {
    let server = FakeServer::start(Arc::new(|_, stream| {
        let text = json!({
            "message": format!(
                "no picture for {PHONE_JID} at https://pps.whatsapp.net/v/t/secret-path?oe=ffff&sig=secret-signature using {EVOLUTION_KEY}"
            ),
            "status": 500,
        })
        .to_string();
        let _ = respond(
            stream,
            500,
            &[("Content-Type", "application/json")],
            text.as_bytes(),
        );
    }));
    let client = evolution_client(&server, Duration::from_secs(5));
    let contact = client
        .find_contact_picture(PHONE_JID)
        .await
        .expect_err("HTTP 500 propagates");
    let profile = client
        .profile_picture_url(PHONE_JID)
        .await
        .expect_err("HTTP 500 propagates");
    for error in [contact, profile] {
        assert!(
            matches!(error, EvolutionError::Response { status: 500, .. }),
            "HTTP status is preserved"
        );
        let text = format!("{error} {error:?}");
        assert!(!text.contains(PHONE_JID));
        assert!(!text.contains("5511000000000"));
        assert!(!text.contains("secret-path"));
        assert!(!text.contains("secret-signature"));
        assert!(!text.contains("pps.whatsapp.net"));
        assert!(!text.contains("whatsapp.net"));
        assert!(!text.contains(EVOLUTION_KEY));
    }
    assert_eq!(server.count(), 2);
}

#[tokio::test]
async fn picture_lookups_increment_evolution_metrics() {
    let registration = Registry::new();
    let metrics = BaseMetrics::register(&registration).expect("metrics");
    let server = evolution_server(|request| {
        let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
        if request.path().starts_with("/chat/findContacts/") {
            let jid = body["where"]["remoteJid"].as_str().unwrap_or_default();
            if jid == OTHER_JID {
                return (500, json!({"message": "failed"}));
            }
            return (
                200,
                json!([{"remoteJid": jid, "profilePicUrl": "https://pps.whatsapp.net/a?oe=1"}]),
            );
        }
        (
            200,
            json!({"wuid": PHONE_JID, "profilePictureUrl": "https://pps.whatsapp.net/b?oe=1"}),
        )
    });
    let client = EvolutionClient::new(
        ConfigEvolution::new(
            &server.base,
            INSTANCE,
            Secret::new(EVOLUTION_KEY.to_owned()),
        )
        .expect("valid evolution configuration")
        .with_metrics(metrics.clone()),
    )
    .expect("evolution client");
    assert_eq!(
        client
            .find_contact_picture(PHONE_JID)
            .await
            .expect("contact lookup"),
        Some("https://pps.whatsapp.net/a?oe=1".to_owned())
    );
    assert_eq!(
        client
            .profile_picture_url(PHONE_JID)
            .await
            .expect("profile lookup"),
        Some("https://pps.whatsapp.net/b?oe=1".to_owned())
    );
    client
        .find_contact_picture(OTHER_JID)
        .await
        .expect_err("HTTP 500 propagates");
    client
        .find_contact_picture("")
        .await
        .expect_err("invalid JID propagates");
    assert_eq!(metrics.evolution_calls.value(), 3);
    assert_eq!(metrics.evolution_errors.value(), 1);
}

#[tokio::test]
async fn picture_lookup_times_out_after_eight_seconds_without_retry() {
    let server = FakeServer::start(Arc::new(|_, stream| {
        let mut buffer = [0u8; 64];
        while stream.read(&mut buffer).unwrap_or(0) > 0 {}
    }));
    let client = evolution_client(&server, Duration::from_secs(30));
    let started = Instant::now();
    let result = tokio::time::timeout(
        Duration::from_secs(15),
        client.find_contact_picture(PHONE_JID),
    )
    .await
    .expect("the lookup times out on its own");
    let elapsed = started.elapsed();
    let error = result.expect_err("timeout is an error");
    assert!(
        matches!(error, EvolutionError::Network(_)),
        "timeout becomes a network error"
    );
    assert!(
        elapsed >= Duration::from_secs(7),
        "the lookup returned before the eight second timeout"
    );
    assert!(elapsed < Duration::from_secs(15));
    let text = format!("{error} {error:?}");
    assert!(!text.contains("5511000000000"));
    assert!(!text.contains("pps.whatsapp.net"));
    assert_eq!(server.count(), 1);
}

#[tokio::test]
async fn cdn_downloads_jpeg_png_and_webp_with_detected_metadata() {
    let jpeg = fixture("tiny.jpg");
    let png = fixture("tiny.png");
    let webp = fixture("tiny.webp");
    let lossless = fixture("tiny_lossless.webp");
    let bodies = Arc::new(BTreeMap::from([
        ("/img/jpeg", jpeg.clone()),
        ("/img/png", png.clone()),
        ("/img/webp", webp.clone()),
        ("/img/lossless", lossless.clone()),
    ]));
    let served = Arc::clone(&bodies);
    let server = FakeServer::start(Arc::new(move |request, stream| {
        let body = served.get(request.path()).cloned().unwrap_or_default();
        let _ = respond(stream, 200, &[("Content-Type", "text/plain")], &body);
    }));
    let policy = default_policy();
    let cases = [
        (
            "/img/jpeg",
            "image/jpeg",
            3,
            2,
            "111fe1a6e0a8528656d954777016887d701be5e3feb2e3f988f65f75cc06a038",
            jpeg.clone(),
        ),
        (
            "/img/png",
            "image/png",
            2,
            3,
            "8239c12f556bcc671b2a7870d78fab46c1d461540dfd8e825172333fcd908cee",
            png.clone(),
        ),
        (
            "/img/webp",
            "image/webp",
            4,
            3,
            "7c212b852c7a9e6b0dd2da937b68a42ddd683a3afd55f01b8e6330f9780846f6",
            webp.clone(),
        ),
        (
            "/img/lossless",
            "image/webp",
            5,
            4,
            "8a02efcdc0c1cdb6badf3e839468c8505a67155196b925e79c3634766ff3af61",
            lossless.clone(),
        ),
    ];
    for (path, mime, width, height, sha256, expected_bytes) in cases {
        let image = download_with_base(&cdn_url(path), &policy, &server.base)
            .await
            .expect("the fixture image is accepted");
        assert_eq!(image.mime, mime);
        assert_eq!(image.width, width);
        assert_eq!(image.height, height);
        assert_eq!(image.sha256, sha256);
        assert_eq!(image.bytes, expected_bytes);
    }
    let requests = server.requests();
    assert_eq!(requests.len(), 4);
    for request in &requests {
        assert_eq!(request.method, "GET");
        assert!(!request.headers.contains_key("cookie"));
        assert!(!request.headers.contains_key("authorization"));
    }
    assert_eq!(AVATAR_DOWNLOAD_TIMEOUT, Duration::from_secs(10));
    assert_eq!(MAX_AVATAR_BYTES, 256 * 1024);
    assert_eq!(MAX_AVATAR_DIMENSION, 1024);
}

#[tokio::test]
async fn cdn_allows_http_only_when_require_https_is_false() {
    let png = fixture("tiny.png");
    let body = png.clone();
    let server = FakeServer::start(Arc::new(move |_, stream| {
        let _ = respond(stream, 200, &[("Content-Type", "image/png")], &body);
    }));
    let policy = CdnPolicy {
        hosts: vec![CDN_HOST.to_owned()],
        require_https: false,
    };
    let image = download_with_base(
        &format!("http://{CDN_HOST}/img/png?oe={FUTURE_OE:x}"),
        &policy,
        &server.base,
    )
    .await
    .expect("http is allowed when require_https is false");
    assert_eq!(image.mime, "image/png");
    assert_eq!(image.width, 2);
    assert_eq!(image.height, 3);
}

#[tokio::test]
async fn cdn_classifies_403_404_410_as_expired() {
    let server = FakeServer::start(Arc::new(|request, stream| {
        let status = match request.path() {
            "/img/403" => 403,
            "/img/404" => 404,
            "/img/410" => 410,
            _ => 500,
        };
        let _ = respond(stream, status, &[("Content-Type", "text/plain")], b"nope");
    }));
    let policy = default_policy();
    for path in ["/img/403", "/img/404", "/img/410"] {
        let error = download_with_base(&cdn_url(path), &policy, &server.base)
            .await
            .expect_err("expired CDN status is an error");
        assert_eq!(error, AvatarError::Expired);
    }
    assert_eq!(server.count(), 3);
}

#[tokio::test]
async fn cdn_rejects_html_svg_gif_and_truncated_jpeg_bodies() {
    let jpeg = fixture("tiny.jpg");
    let truncated = jpeg[..jpeg.len() / 2].to_vec();
    let bodies = Arc::new(BTreeMap::from([
        (
            "/img/html",
            b"<!doctype html><html><body>not an image</body></html>".to_vec(),
        ),
        (
            "/img/svg",
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>".to_vec(),
        ),
        (
            "/img/gif",
            b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff!\xf9\x04\x01\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;".to_vec(),
        ),
        ("/img/truncated", truncated),
    ]));
    let served = Arc::clone(&bodies);
    let server = FakeServer::start(Arc::new(move |request, stream| {
        let body = served.get(request.path()).cloned().unwrap_or_default();
        let content_type = match request.path() {
            "/img/html" => "text/html",
            "/img/svg" => "image/svg+xml",
            "/img/gif" => "image/gif",
            _ => "image/jpeg",
        };
        let _ = respond(stream, 200, &[("Content-Type", content_type)], &body);
    }));
    let policy = default_policy();
    for path in ["/img/html", "/img/svg", "/img/gif"] {
        let error = download_with_base(&cdn_url(path), &policy, &server.base)
            .await
            .expect_err("unsupported content is refused");
        assert_eq!(error, AvatarError::UnsupportedType);
    }
    let error = download_with_base(&cdn_url("/img/truncated"), &policy, &server.base)
        .await
        .expect_err("truncated JPEG is refused");
    assert_eq!(error, AvatarError::InvalidImage);
}

#[tokio::test]
async fn cdn_accepts_only_status_200_and_never_follows_redirects() {
    let target = FakeServer::start(Arc::new(|_, stream| {
        let _ = respond(
            stream,
            200,
            &[("Content-Type", "image/png")],
            &fixture("tiny.png"),
        );
    }));
    let png = fixture("tiny.png");
    let location_cross = format!("{}/img/png", target.base);
    let server = FakeServer::start(Arc::new(move |request, stream| match request.path() {
        "/img/201" => {
            let _ = respond(stream, 201, &[("Content-Type", "image/png")], &png);
        }
        "/img/204" => {
            let _ = respond(stream, 204, &[("Content-Type", "image/png")], &[]);
        }
        "/img/206" => {
            let _ = respond(stream, 206, &[("Content-Type", "image/png")], &png);
        }
        "/img/500" => {
            let _ = respond(stream, 500, &[("Content-Type", "text/plain")], b"error");
        }
        "/img/redirect-cross" => {
            let _ = respond(stream, 302, &[("Location", location_cross.as_str())], b"");
        }
        "/img/redirect-http" => {
            let _ = respond(
                stream,
                301,
                &[("Location", "http://example.invalid/img/png")],
                b"",
            );
        }
        "/img/redirect-relative" => {
            let _ = respond(stream, 307, &[("Location", "/img/201")], b"");
        }
        "/img/redirect-invalid" => {
            let _ = respond(
                stream,
                308,
                &[("Location", "https://example.invalid/img/png")],
                b"",
            );
        }
        _ => {
            let _ = respond(stream, 404, &[("Content-Type", "text/plain")], b"missing");
        }
    }));
    let policy = default_policy();
    let cases = [
        ("/img/201", 201),
        ("/img/204", 204),
        ("/img/206", 206),
        ("/img/500", 500),
        ("/img/redirect-cross", 302),
        ("/img/redirect-http", 301),
        ("/img/redirect-relative", 307),
        ("/img/redirect-invalid", 308),
    ];
    for (path, status) in cases {
        let error = download_with_base(&cdn_url(path), &policy, &server.base)
            .await
            .expect_err("only HTTP 200 is accepted");
        assert_eq!(error, AvatarError::Status(status));
    }
    assert_eq!(target.count(), 0);
    assert_eq!(server.count(), 8);
}

#[tokio::test]
async fn cdn_ignores_declared_content_type_and_validates_magic_bytes() {
    let jpeg = fixture("tiny.jpg");
    let jpeg_for_server = jpeg.clone();
    let server = FakeServer::start(Arc::new(move |request, stream| {
        let (content_type, body) = match request.path() {
            "/img/jpeg-as-html" => ("text/html", jpeg_for_server.clone()),
            "/img/html-as-jpeg" => (
                "image/jpeg",
                b"<html><body>not an image</body></html>".to_vec(),
            ),
            _ => ("application/octet-stream", Vec::new()),
        };
        let _ = respond(stream, 200, &[("Content-Type", content_type)], &body);
    }));
    let policy = default_policy();
    let image = download_with_base(&cdn_url("/img/jpeg-as-html"), &policy, &server.base)
        .await
        .expect("magic bytes win over the CDN header");
    assert_eq!(image.mime, "image/jpeg");
    assert_eq!(image.bytes, jpeg);
    let error = download_with_base(&cdn_url("/img/html-as-jpeg"), &policy, &server.base)
        .await
        .expect_err("an image content type does not make HTML an image");
    assert_eq!(error, AvatarError::UnsupportedType);
}

#[tokio::test]
async fn cdn_rejects_oversize_by_content_length_and_by_stream() {
    let server = FakeServer::start(Arc::new(|request, stream| match request.path() {
        "/img/header" => {
            let declared = MAX_AVATAR_BYTES + 1;
            let head = format!(
                "HTTP/1.1 200 STATUS\r\nContent-Type: image/png\r\nContent-Length: {declared}\r\nConnection: close\r\n\r\n"
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.flush();
            let mut buffer = [0u8; 16];
            while stream.read(&mut buffer).unwrap_or(0) > 0 {}
        }
        "/img/stream" => {
            let head =
                "HTTP/1.1 200 STATUS\r\nContent-Type: image/png\r\nConnection: close\r\n\r\n";
            if stream.write_all(head.as_bytes()).is_ok() {
                let png = fixture("tiny.png");
                let _ = stream.write_all(&png);
                let chunk = vec![0u8; 4096];
                for _ in 0..80 {
                    if stream.write_all(&chunk).is_err() {
                        break;
                    }
                }
            }
            let _ = stream.flush();
        }
        _ => {
            let _ = respond(stream, 404, &[("Content-Type", "text/plain")], b"missing");
        }
    }));
    let policy = default_policy();
    let error = download_with_base(&cdn_url("/img/header"), &policy, &server.base)
        .await
        .expect_err("oversize Content-Length is refused");
    assert_eq!(error, AvatarError::TooLarge);
    let error = download_with_base(&cdn_url("/img/stream"), &policy, &server.base)
        .await
        .expect_err("stream overflow is refused");
    assert_eq!(error, AvatarError::TooLarge);
}

#[tokio::test]
async fn cdn_times_out_after_ten_seconds() {
    let server = FakeServer::start(Arc::new(|_, stream| {
        let mut buffer = [0u8; 64];
        while stream.read(&mut buffer).unwrap_or(0) > 0 {}
    }));
    let started = Instant::now();
    let result = tokio::time::timeout(
        Duration::from_secs(15),
        download_with_base(&cdn_url("/img/slow"), &default_policy(), &server.base),
    )
    .await
    .expect("the download times out on its own");
    let elapsed = started.elapsed();
    let error = result.expect_err("timeout is an error");
    assert_eq!(error, AvatarError::Timeout);
    assert!(
        elapsed >= Duration::from_secs(9),
        "the download returned before the ten second timeout"
    );
    assert!(elapsed < Duration::from_secs(15));
    let text = format!("{error} {error:?}");
    assert!(!text.contains(CDN_HOST));
    assert!(!text.contains(CDN_MARKER));
    assert_eq!(server.count(), 1);
}

#[tokio::test]
async fn policy_rejects_unsafe_urls_before_any_request() {
    let png = fixture("tiny.png");
    let body = png.clone();
    let server = FakeServer::start(Arc::new(move |_, stream| {
        let _ = respond(stream, 200, &[("Content-Type", "image/png")], &body);
    }));
    let policy = default_policy();
    let empty = CdnPolicy {
        hosts: Vec::new(),
        require_https: true,
    };
    let cases: Vec<(&str, &CdnPolicy, AvatarError)> = vec![
        (
            "https://evil.example/img.png",
            &policy,
            AvatarError::HostNotAllowed,
        ),
        (
            "https://127.0.0.1/img.png",
            &policy,
            AvatarError::HostNotAllowed,
        ),
        (
            "https://[::1]/img.png",
            &policy,
            AvatarError::HostNotAllowed,
        ),
        (
            "https://user:pass@pps.whatsapp.net/img.png",
            &policy,
            AvatarError::UserInfo,
        ),
        (
            "https://user@pps.whatsapp.net/img.png",
            &policy,
            AvatarError::UserInfo,
        ),
        (
            "https://@pps.whatsapp.net/img.png",
            &policy,
            AvatarError::UserInfo,
        ),
        (
            "https://pps.whatsapp.net:8443/img.png",
            &policy,
            AvatarError::ExplicitPort,
        ),
        (
            "https://pps.whatsapp.net:443/img.png",
            &policy,
            AvatarError::ExplicitPort,
        ),
        (
            "http://pps.whatsapp.net/img.png",
            &policy,
            AvatarError::HttpsRequired,
        ),
        (
            "ftp://pps.whatsapp.net/img.png",
            &policy,
            AvatarError::SchemeNotAllowed,
        ),
        ("file:///etc/passwd", &policy, AvatarError::SchemeNotAllowed),
        (
            "data:image/png;base64,AAAA",
            &policy,
            AvatarError::SchemeNotAllowed,
        ),
        ("not a url", &policy, AvatarError::InvalidUrl),
        (
            "https://pps.whatsapp.net./img.png",
            &policy,
            AvatarError::HostNotAllowed,
        ),
        (
            "https://pps.whatsapp.net/img.png",
            &empty,
            AvatarError::HostNotAllowed,
        ),
    ];
    for (url, current_policy, expected) in cases {
        let error = download_with_base(url, current_policy, &server.base)
            .await
            .expect_err("unsafe URL is refused");
        assert_eq!(error, expected);
    }
    assert_eq!(server.count(), 0);
    let allowed = CdnPolicy {
        hosts: vec![CDN_HOST.to_owned()],
        require_https: true,
    };
    let image = download_with_base(
        &format!("https://{CDN_HOST}/img.png?oe={FUTURE_OE:x}"),
        &allowed,
        &server.base,
    )
    .await
    .expect("allowlisted https URL is accepted");
    assert_eq!(image.mime, "image/png");
    assert_eq!(server.count(), 1);
}

#[test]
fn validate_rejects_empty_svg_gif_html_and_polyglot() {
    assert_eq!(
        validate(b"").expect_err("empty is refused"),
        AvatarError::Empty
    );
    let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><rect/></svg>";
    assert_eq!(
        validate(svg).expect_err("SVG is refused"),
        AvatarError::UnsupportedType
    );
    let html = b"<!doctype html><html><body>hello</body></html>";
    assert_eq!(
        validate(html).expect_err("HTML is refused"),
        AvatarError::UnsupportedType
    );
    let gif = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff!\xf9\x04\x01\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";
    assert_eq!(
        validate(gif).expect_err("GIF is refused"),
        AvatarError::UnsupportedType
    );
    let png = fixture("tiny.png");
    let mut png_html = png.clone();
    png_html.extend_from_slice(b"<html><body>polyglot</body></html>");
    assert!(matches!(
        validate(&png_html),
        Err(AvatarError::InvalidImage)
    ));
    let mut html_png = b"<html><body>".to_vec();
    html_png.extend_from_slice(&png);
    assert!(matches!(
        validate(&html_png),
        Err(AvatarError::UnsupportedType)
    ));
    let mut gif_jpeg = b"GIF89a".to_vec();
    gif_jpeg.extend_from_slice(&fixture("tiny.jpg"));
    assert!(matches!(
        validate(&gif_jpeg),
        Err(AvatarError::UnsupportedType)
    ));
    let jpeg = fixture("tiny.jpg");
    let mut jpeg_html = jpeg.clone();
    jpeg_html.extend_from_slice(b"<html></html>");
    assert!(matches!(
        validate(&jpeg_html),
        Err(AvatarError::InvalidImage)
    ));
    let mut magic_html = vec![0xFF, 0xD8, 0xFF];
    magic_html.extend_from_slice(b"<html><body>not a jpeg</body></html>\xFF\xD9");
    assert!(matches!(
        validate(&magic_html),
        Err(AvatarError::InvalidImage)
    ));
}

#[test]
fn validate_rejects_truncated_and_malformed_images() {
    let jpeg = fixture("tiny.jpg");
    for cut in [4, 12, 30, 100] {
        assert!(matches!(
            validate(&jpeg[..cut]),
            Err(AvatarError::InvalidImage)
        ));
    }
    let mut no_eoi = jpeg.clone();
    no_eoi.truncate(no_eoi.len() - 2);
    assert!(matches!(validate(&no_eoi), Err(AvatarError::InvalidImage)));
    let png = fixture("tiny.png");
    assert!(matches!(
        validate(&png[..png.len() - 1]),
        Err(AvatarError::InvalidImage)
    ));
    let mut zero_width = png.clone();
    zero_width[16..20].copy_from_slice(&[0, 0, 0, 0]);
    assert!(matches!(
        validate(&zero_width),
        Err(AvatarError::InvalidImage)
    ));
    let mut zero_height = png.clone();
    zero_height[20..24].copy_from_slice(&[0, 0, 0, 0]);
    assert!(matches!(
        validate(&zero_height),
        Err(AvatarError::InvalidImage)
    ));
    let webp = fixture("tiny.webp");
    assert!(matches!(
        validate(&webp[..webp.len() - 1]),
        Err(AvatarError::InvalidImage)
    ));
    let lossless = fixture("tiny_lossless.webp");
    assert!(matches!(
        validate(&lossless[..lossless.len() - 1]),
        Err(AvatarError::InvalidImage)
    ));
    assert!(matches!(
        validate(&[0xFF, 0xD8, 0xFF, 0xD9]),
        Err(AvatarError::InvalidImage)
    ));
}

#[test]
fn validate_enforces_dimension_boundaries() {
    let max = fixture("max_1024.png");
    let image = validate(&max).expect("1024x1024 is accepted");
    assert_eq!(image.mime, "image/png");
    assert_eq!(image.width, 1024);
    assert_eq!(image.height, 1024);
    assert_eq!(
        image.sha256,
        "b9538a90c91783340d309eadb6db2111a94a6aac1917acb079bd6119ddc3a135"
    );
    let over = fixture("over_1025.png");
    assert_eq!(
        validate(&over).expect_err("1025px width is refused"),
        AvatarError::DimensionsTooLarge
    );
    let png = fixture("tiny.png");
    let mut tall = png.clone();
    tall[20..24].copy_from_slice(&1025u32.to_be_bytes());
    assert_eq!(
        validate(&tall).expect_err("1025px height is refused"),
        AvatarError::DimensionsTooLarge
    );
    let lossless = fixture("tiny_lossless.webp");
    let image = validate(&lossless).expect("lossless webp is accepted");
    assert_eq!(image.mime, "image/webp");
    assert_eq!(image.width, 5);
    assert_eq!(image.height, 4);
    let image = validate(&png).expect("tiny png is accepted");
    assert_eq!((image.width, image.height), (2, 3));
    assert_eq!(image.bytes, png);
}

#[test]
fn oe_expired_parses_hex_expiry_boundaries_and_malformed_values() {
    let now = NOW;
    let url = |oe: &str| format!("https://{CDN_HOST}/v/t/file?oh=abc&oe={oe}&sig=xyz");
    assert!(!oe_expired(&url(&format!("{:x}", now + 1)), now));
    assert!(!oe_expired(&url(&format!("{:X}", now + 86_400)), now));
    assert!(oe_expired(&url(&format!("{:x}", now)), now));
    assert!(oe_expired(&url(&format!("{:x}", now - 1)), now));
    assert!(oe_expired(
        &format!("https://{CDN_HOST}/v/t/file?oh=abc&sig=xyz"),
        now
    ));
    assert!(oe_expired(&url(""), now));
    assert!(oe_expired(&url("zzzz"), now));
    assert!(oe_expired(&url("0x10"), now));
    assert!(oe_expired(&url("fffffffffffffffff"), now));
    assert!(oe_expired("not a url", now));
    assert!(!oe_expired(
        &format!("https://{CDN_HOST}/v/t/file?oe={:x}", now + 60),
        now
    ));
}

#[tokio::test]
async fn errors_never_display_urls_or_identifiers() {
    let marked_url =
        format!("https://{CDN_HOST}/v/t/{CDN_MARKER}?oe={FUTURE_OE:x}&sig={CDN_MARKER}");
    let wrong_host = CdnPolicy {
        hosts: vec!["other.example".to_owned()],
        require_https: true,
    };
    let server = FakeServer::start(Arc::new(|_, stream| {
        let _ = respond(stream, 500, &[("Content-Type", "text/plain")], b"error");
    }));
    let jpeg = fixture("tiny.jpg");
    let errors = vec![
        download(&marked_url, &wrong_host)
            .await
            .expect_err("host mismatch is refused"),
        download(
            &format!("http://{CDN_HOST}/{CDN_MARKER}?oe={FUTURE_OE:x}"),
            &default_policy(),
        )
        .await
        .expect_err("http is refused when https is required"),
        download_with_base(&marked_url, &default_policy(), &server.base)
            .await
            .expect_err("HTTP 500 is an error"),
        validate(b"<svg/>").expect_err("SVG is refused"),
        validate(b"not an image at all").expect_err("plain text is refused"),
        validate(&fixture("over_1025.png")).expect_err("oversize dimensions are refused"),
        validate(&jpeg[..jpeg.len() / 2]).expect_err("truncated JPEG is refused"),
    ];
    assert_eq!(errors.len(), 7);
    for error in errors {
        let text = format!("{error} {error:?}");
        assert!(!text.contains(CDN_HOST));
        assert!(!text.contains(CDN_MARKER));
        assert!(!text.contains("oe="));
        assert!(!text.contains("sig="));
        assert!(!text.contains("5511000000000"));
    }
}
