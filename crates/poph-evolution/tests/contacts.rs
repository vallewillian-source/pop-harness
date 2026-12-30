use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use poph_evolution::{
    ConfigEvolution, EvolutionClient, EvolutionError, ProfileData, build_details,
    parse_contacts_event, parse_contacts_snapshot, parse_number_status, profile_observation,
};
use poph_types::{AddressBookName, Capabilities, Manifest, ObservationSource, Secret};
use serde_json::{Value, json};

const EVOLUTION_KEY: &str = "evolution-key-contacts-tests";
const INSTANCE: &str = "fictional-instance";
const OWN_PHONE: &str = "5511990000099";
const OBSERVED_AT: i64 = 1_700_000_000_000;

fn fixture(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/contacts")
        .join(name);
    let bytes = std::fs::read(path).expect("contact fixture");
    serde_json::from_slice(&bytes).expect("contact fixture JSON")
}

#[test]
fn upsert_list_sets_clear_and_keep_names_and_survives_malformed_items() {
    let body = fixture("upsert-list.json");
    let observations = parse_contacts_event(&body, Some(OWN_PHONE), OBSERVED_AT);
    assert_eq!(observations.len(), 4);

    let alice = &observations[0];
    assert_eq!(alice.external_key, "5511990000001");
    assert_eq!(alice.phone.as_deref(), Some("5511990000001"));
    assert_eq!(alice.alias.as_deref(), Some("100000000000101@lid"));
    assert_eq!(
        alice.address_book_name,
        AddressBookName::Set("Alice Example".to_owned())
    );
    assert_eq!(alice.profile_name.as_deref(), Some("Alice Profile"));
    assert_eq!(alice.source, ObservationSource::AddressBookEvent);
    assert_eq!(alice.line_phone.as_deref(), Some(OWN_PHONE));
    assert_eq!(alice.observed_at, OBSERVED_AT);

    let bob = &observations[1];
    assert_eq!(bob.external_key, "100000000000102@lid");
    assert_eq!(bob.phone, None);
    assert_eq!(bob.alias.as_deref(), Some("100000000000102@lid"));
    assert_eq!(
        bob.address_book_name,
        AddressBookName::Set("Bob Example".to_owned())
    );

    let number_named = &observations[2];
    assert_eq!(number_named.external_key, "5511990000002");
    assert_eq!(number_named.address_book_name, AddressBookName::Clear);

    let unnamed = &observations[3];
    assert_eq!(unnamed.external_key, "5511990000003");
    assert_eq!(unnamed.address_book_name, AddressBookName::Keep);
    assert_eq!(unnamed.alias.as_deref(), Some("100000000000103@lid"));
}

#[test]
fn upsert_single_object_is_ignored() {
    let body = fixture("upsert-single.json");
    let observations = parse_contacts_event(&body, Some(OWN_PHONE), OBSERVED_AT);
    assert!(observations.is_empty());
}

#[test]
fn contacts_update_is_ignored() {
    let body = fixture("update.json");
    let observations = parse_contacts_event(&body, Some(OWN_PHONE), OBSERVED_AT);
    assert!(observations.is_empty());
}

#[test]
fn snapshot_uses_profile_name_and_empty_becomes_none() {
    let body = fixture("snapshot.json");
    let observations = parse_contacts_snapshot(&body, Some(OWN_PHONE), OBSERVED_AT);
    assert_eq!(observations.len(), 3);

    let alice = &observations[0];
    assert_eq!(alice.external_key, "5511990000001");
    assert_eq!(alice.profile_name.as_deref(), Some("Alice Profile"));
    assert_eq!(alice.address_book_name, AddressBookName::Keep);
    assert_eq!(alice.source, ObservationSource::Snapshot);
    assert_eq!(alice.details, None);

    let unnamed = &observations[1];
    assert_eq!(unnamed.external_key, "5511990000006");
    assert_eq!(unnamed.profile_name, None);

    let bob = &observations[2];
    assert_eq!(bob.external_key, "100000000000102@lid");
    assert_eq!(bob.profile_name.as_deref(), Some("Bob Lid Profile"));
}

#[test]
fn malformed_snapshot_does_not_break_the_batch() {
    let body = json!([
        {"remoteJid": "5511990000001@s.whatsapp.net", "pushName": "Alice Example"},
        42,
        {"pushName": "Missing Jid"},
        {"remoteJid": "5511990000008@s.whatsapp.net", "pushName": "Carol Example"},
    ]);
    let observations = parse_contacts_snapshot(&body, None, OBSERVED_AT);
    assert_eq!(observations.len(), 2);
    assert_eq!(observations[1].external_key, "5511990000008");
}

#[test]
fn number_check_uses_jid_and_same_key_with_or_without_ninth_digit() {
    let without_ninth = parse_number_status(&json!([{
        "jid": "5511990000001@s.whatsapp.net",
        "exists": true,
        "number": "551190000001",
    }]))
    .expect("real evolution response without ninth digit");
    assert!(without_ninth.exists);
    assert_eq!(without_ninth.phone.as_deref(), Some("5511990000001"));
    assert_eq!(
        without_ninth.jid.as_deref(),
        Some("5511990000001@s.whatsapp.net")
    );
    assert_eq!(without_ninth.lid, None);
    assert_eq!(without_ninth.external_key("551190000001"), "5511990000001");

    let with_ninth = parse_number_status(&json!([{
        "jid": "5511990000001@s.whatsapp.net",
        "exists": true,
        "number": "5511990000001",
    }]))
    .expect("real evolution response with ninth digit");
    assert!(with_ninth.exists);
    assert_eq!(with_ninth.phone.as_deref(), Some("5511990000001"));
    assert_eq!(with_ninth.external_key("5511990000001"), "5511990000001");
    assert_eq!(
        without_ninth.external_key("551190000001"),
        with_ninth.external_key("5511990000001")
    );

    let missing = parse_number_status(&json!([{
        "jid": "551190000001@s.whatsapp.net",
        "exists": false,
        "number": "551190000001",
    }]))
    .expect("real evolution response for a missing number");
    assert!(!missing.exists);
    assert_eq!(missing.phone, None);
    assert_eq!(missing.jid, None);
    assert_eq!(missing.lid, None);
    assert_eq!(missing.external_key("551190000001"), "551190000001");
}

#[test]
fn number_check_keeps_only_lid_jids_and_never_the_lid_word() {
    let literal = parse_number_status(&json!([{
        "jid": "5511990000001@s.whatsapp.net",
        "exists": true,
        "number": "5511990000001",
        "lid": "lid",
        "name": "Example Contact",
    }]))
    .expect("real evolution response with literal lid");
    assert_eq!(literal.phone.as_deref(), Some("5511990000001"));
    assert_eq!(literal.lid, None);
    assert_eq!(literal.external_key("5511990000001"), "5511990000001");

    let real_lid = parse_number_status(&json!([{
        "jid": "5511990000001@s.whatsapp.net",
        "exists": true,
        "number": "5511990000001",
        "lid": "100000000000101@lid",
    }]))
    .expect("response with a lid jid");
    assert_eq!(real_lid.phone.as_deref(), Some("5511990000001"));
    assert_eq!(real_lid.lid.as_deref(), Some("100000000000101@lid"));
    assert_eq!(real_lid.external_key("5511990000001"), "5511990000001");

    let lid_only = parse_number_status(&json!([{
        "jid": "100000000000102@lid",
        "exists": true,
        "number": "100000000000102@lid",
        "lid": "lid",
    }]))
    .expect("lid-only response");
    assert_eq!(lid_only.phone, None);
    assert_eq!(lid_only.lid.as_deref(), Some("100000000000102@lid"));
    assert_eq!(
        lid_only.external_key("100000000000102@lid"),
        "100000000000102@lid"
    );
}

#[test]
fn number_check_rejects_unexpected_bodies() {
    for body in [
        json!({}),
        json!([]),
        json!("ok"),
        json!([{"exists": false}, {"exists": true}]),
        json!([{"exists": "yes", "jid": "5511990000001@s.whatsapp.net"}]),
        json!([{"exists": true}]),
        json!([{"exists": true, "jid": "5511990000001"}]),
        json!([{"exists": true, "jid": "5511990000001@g.us"}]),
        json!([{"exists": true, "jid": "abc@s.whatsapp.net"}]),
        json!([42]),
    ] {
        assert!(parse_number_status(&body).is_err(), "body accepted: {body}");
    }
}

#[test]
fn profile_details_keeps_only_known_keys_and_limits_websites() {
    let business = fixture("business-profile.json");
    let details =
        build_details(Some("Available in fictional tests"), &business).expect("profile details");
    assert_eq!(details["version"], 1);
    assert_eq!(details["about"], "Available in fictional tests");
    let business = &details["business"];
    assert_eq!(business["email"], "hello@example.com");
    assert_eq!(business["description"], "A fictional shop");
    assert_eq!(business["category"], "Retail");
    assert_eq!(business["address"], "1 Fictional Street");
    assert_eq!(business["website"].as_array().expect("websites").len(), 3);
    assert!(business.get("profilePicUrl").is_none());
    assert!(business.get("unknownField").is_none());
    assert!(business.get("wid").is_none());
    assert!(serde_json::to_vec(&details).expect("details bytes").len() <= 8 * 1024);
}

#[test]
fn profile_about_accepts_string_and_object_forms() {
    for (fixture_name, expected) in [
        ("profile-status-string.json", "Available in fictional tests"),
        ("profile-status-object.json", "Busy in fictional tests"),
    ] {
        let status = fixture(fixture_name);
        let profile = ProfileData {
            status,
            business: json!({}),
        };
        let observation = profile_observation(
            "5511990000001@s.whatsapp.net",
            Some("100000000000101@lid"),
            &profile,
            Some(OWN_PHONE),
            OBSERVED_AT,
        )
        .expect("profile observation");
        assert_eq!(observation.source, ObservationSource::Profile);
        assert_eq!(observation.external_key, "5511990000001");
        assert_eq!(observation.details.expect("details")["about"], expected);
    }
}

#[test]
fn profile_details_truncate_to_contract_limits() {
    let long_about = "a".repeat(900);
    let business = json!({
        "description": "b".repeat(1400),
        "email": "hello@example.com",
    });
    let details = build_details(Some(&long_about), &business).expect("profile details");
    assert_eq!(
        details["about"].as_str().expect("about").chars().count(),
        700
    );
    assert_eq!(
        details["business"]["description"]
            .as_str()
            .expect("description")
            .chars()
            .count(),
        1000
    );
    let control = build_details(Some("clean\u{7} text"), &json!({})).expect("details");
    assert_eq!(control["about"], "clean text");
}

#[test]
fn profile_with_empty_fields_has_no_details() {
    let profile = ProfileData {
        status: json!({"status": ""}),
        business: json!({"email": "", "description": "   "}),
    };
    let observation = profile_observation(
        "5511990000001@s.whatsapp.net",
        None,
        &profile,
        None,
        OBSERVED_AT,
    )
    .expect("profile observation");
    assert_eq!(observation.details, None);
    assert_eq!(observation.business_name, None);
}

#[test]
fn old_manifest_without_contact_capabilities_stays_valid() {
    let body = json!({
        "name": "Legacy",
        "kind": "legacy",
        "version": "1.0.0",
        "protocol": 1,
        "capabilities": {"text": true},
        "configuration": {"type": "object", "properties": {}}
    });
    let manifest: Manifest = serde_json::from_value(body).expect("old manifest parses");
    assert_eq!(
        manifest.capabilities,
        Capabilities {
            text: true,
            ..Capabilities::default()
        }
    );
    assert!(!manifest.capabilities.contacts);
    assert!(!manifest.capabilities.start_conversation);
    assert_eq!(manifest.validate(), Ok(()));
}

#[derive(Clone, Debug)]
struct CapturedRequest {
    method: String,
    target: String,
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
        body,
    }
}

fn respond(stream: &mut TcpStream, status: u16, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status} STATUS\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn evolution_server(
    handler: impl Fn(&CapturedRequest) -> (u16, Value) + Send + Sync + 'static,
) -> FakeServer {
    FakeServer::start(Arc::new(move |request, stream| {
        let (status, body) = handler(request);
        respond(stream, status, body.to_string().as_bytes());
    }))
}

fn evolution_client(server: &FakeServer) -> EvolutionClient {
    EvolutionClient::new(
        ConfigEvolution::new(
            &server.base,
            INSTANCE,
            Secret::new(EVOLUTION_KEY.to_owned()),
        )
        .expect("valid evolution configuration")
        .with_timeout(Duration::from_secs(5)),
    )
    .expect("evolution client")
}

#[tokio::test]
async fn find_contacts_posts_empty_where_without_pagination() {
    let snapshot = fixture("snapshot.json");
    let server = evolution_server(move |_| (200, snapshot.clone()));
    let client = evolution_client(&server);
    let observations = client
        .find_contacts(Some(OWN_PHONE), OBSERVED_AT)
        .await
        .expect("contact list succeeds");
    assert_eq!(observations.len(), 3);
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path(), format!("/chat/findContacts/{INSTANCE}"));
    let body: Value = serde_json::from_str(&requests[0].body_text()).expect("JSON body");
    assert_eq!(body, json!({"where": {}}));
}

#[tokio::test]
async fn find_contacts_over_the_byte_limit_is_a_clear_error() {
    let server = evolution_server(|_| (200, json!([{"padding": "x".repeat(4096)}])));
    let client = evolution_client(&server);
    let error = client
        .find_contacts_with_cap(Some(OWN_PHONE), OBSERVED_AT, 1024)
        .await
        .expect_err("oversized list must fail");
    assert!(
        matches!(error, EvolutionError::ResponseTooLarge { cap: 1024 }),
        "{error}"
    );
}

#[tokio::test]
async fn check_whatsapp_number_posts_real_route_and_reads_jid() {
    let server = evolution_server(|_| {
        (
            200,
            json!([{
                "jid": "5511990000001@s.whatsapp.net",
                "exists": true,
                "number": "551190000001",
                "lid": "lid",
            }]),
        )
    });
    let client = evolution_client(&server);
    let status = client
        .check_whatsapp_number("551190000001")
        .await
        .expect("number check succeeds");
    assert!(status.exists);
    assert_eq!(status.external_key("551190000001"), "5511990000001");
    assert_eq!(status.lid, None);
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(
        requests[0].path(),
        format!("/chat/whatsappNumbers/{INSTANCE}")
    );
    let sent: Value = serde_json::from_str(&requests[0].body_text()).expect("JSON body");
    assert_eq!(sent, json!({"numbers": ["551190000001"]}));
}

#[tokio::test]
async fn check_whatsapp_number_hides_number_and_separates_failures() {
    let cases = [
        (400, json!({"message": "invalid number 551190000001"})),
        (500, json!({"message": "internal failure 551190000001"})),
        (200, json!({"not": "a list"})),
    ];
    for (status_code, body) in cases {
        let server = evolution_server(move |_| (status_code, body.clone()));
        let client = evolution_client(&server);
        let error = client
            .check_whatsapp_number("551190000001")
            .await
            .expect_err("failure must not become a number status");
        let rendered = error.to_string();
        assert!(!rendered.contains("551190000001"), "{rendered}");
        assert!(!rendered.contains("5511900000001"), "{rendered}");
    }

    let server = evolution_server(|_| {
        (
            200,
            json!([{
                "jid": "551190000001@s.whatsapp.net",
                "exists": false,
                "number": "551190000001",
            }]),
        )
    });
    let client = evolution_client(&server);
    let status = client
        .check_whatsapp_number("551190000001")
        .await
        .expect("missing number is a valid answer");
    assert!(!status.exists);
}

#[tokio::test]
async fn check_whatsapp_number_times_out() {
    let server = FakeServer::start(Arc::new(|_, stream| {
        std::thread::sleep(Duration::from_millis(400));
        respond(
            stream,
            200,
            br#"[{"exists":true,"jid":"5511990000001@s.whatsapp.net"}]"#,
        );
    }));
    let client = EvolutionClient::new(
        ConfigEvolution::new(
            &server.base,
            INSTANCE,
            Secret::new(EVOLUTION_KEY.to_owned()),
        )
        .expect("valid evolution configuration")
        .with_timeout(Duration::from_millis(100)),
    )
    .expect("evolution client");
    let error = client
        .check_whatsapp_number("551190000001")
        .await
        .expect_err("a slow answer must fail");
    assert!(
        matches!(error, EvolutionError::Network(ref reason) if reason.contains("timed out")),
        "{error}"
    );
}

#[tokio::test]
async fn fetch_contact_profile_uses_fetch_profile_route() {
    let profile_body = json!({
        "wuid": "5511990000001@s.whatsapp.net",
        "name": "Example Shop",
        "numberExists": true,
        "picture": "https://example.invalid/profile.jpg",
        "status": "Available in fictional tests",
        "isBusiness": true,
        "email": "hello@example.com",
        "description": "A fictional shop",
        "website": "https://example.com",
    });
    let server = evolution_server(move |_| (200, profile_body.clone()));
    let client = evolution_client(&server);
    let profile = client
        .fetch_contact_profile("5511990000001")
        .await
        .expect("profile fetch succeeds");
    let observation = profile_observation(
        "5511990000001@s.whatsapp.net",
        Some("100000000000101@lid"),
        &profile,
        Some(OWN_PHONE),
        OBSERVED_AT,
    )
    .expect("profile observation");
    assert_eq!(observation.business_name.as_deref(), Some("Example Shop"));
    let details = observation.details.expect("details");
    assert_eq!(details["about"], "Available in fictional tests");
    assert_eq!(details["business"]["email"], "hello@example.com");
    assert_eq!(details["business"]["description"], "A fictional shop");
    assert_eq!(
        details["business"]["website"],
        json!(["https://example.com"])
    );
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path(), format!("/chat/fetchProfile/{INSTANCE}"));
    let sent: Value = serde_json::from_str(&requests[0].body_text()).expect("JSON body");
    assert_eq!(sent, json!({"number": "5511990000001"}));
}

#[tokio::test]
async fn fetch_contact_profile_rejects_unexpected_response() {
    let server = evolution_server(|_| (200, json!({"status": "orphan"})));
    let client = evolution_client(&server);
    let error = client
        .fetch_contact_profile("5511990000001")
        .await
        .expect_err("response without wuid is unexpected");
    assert!(
        matches!(error, EvolutionError::InvalidResponse(_)),
        "{error}"
    );
}

#[test]
fn whatsapp_manifest_declares_contacts_and_start_conversation() {
    let server = evolution_server(|_| (200, json!({})));
    let client = evolution_client(&server);
    let whatsapp = poph_evolution::WhatsAppEvolution::new(
        client,
        poph_evolution::ChannelConfig::new(
            poph_types::IntegrationId::generate(),
            Secret::new("webhook-secret-for-tests".to_owned()),
        )
        .expect("channel config"),
        Arc::new(poph_evolution::DiskBlobs::new(std::env::temp_dir())),
    );
    let manifest = poph_types::Integration::manifest(&whatsapp).expect("manifest");
    assert!(manifest.capabilities.contacts);
    assert!(manifest.capabilities.start_conversation);
}
