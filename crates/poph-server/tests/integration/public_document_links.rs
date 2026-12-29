use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use poph_files::blob;
use poph_media::MediaStore;
use poph_server::ServerState;
use poph_server::api::document_links::{
    RATE_LIMIT_PER_MINUTE, create_link, generate_code, hash_code, public_url,
};
use poph_store::{
    Direction, NewAgent, NewChannelAttachment, NewConversation, NewMessage, NewOrg, Origin, Role,
    Store,
};
use poph_types::config::MediaS3Config;
use poph_types::{AgentId, AttachmentId, ConversationId, HarnessConfig, OrgId, Secret};
use reqwest::Client;
use tokio::sync::oneshot;

const BUCKET: &str = "pop-harness-media-test";
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

fn pdf_bytes() -> Vec<u8> {
    let mut bytes = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog >>\nendobj\n".to_vec();
    bytes.extend_from_slice(b"% fake document fixture for the public link tests\n%%EOF\n");
    bytes
}

type FakeObjects = Arc<Mutex<HashMap<String, Vec<u8>>>>;

async fn fake_s3_handler(
    State(objects): State<FakeObjects>,
    method: Method,
    uri: Uri,
    body: Bytes,
) -> Response {
    let path = uri.path().trim_start_matches('/');
    let key = path
        .strip_prefix(&format!("{BUCKET}/"))
        .unwrap_or_default()
        .to_owned();
    match method {
        Method::HEAD => {
            if key.is_empty() {
                return StatusCode::OK.into_response();
            }
            let guard = objects.lock().expect("fake s3 lock");
            let Some(bytes) = guard.get(&key) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            let mut response = StatusCode::OK.into_response();
            if let Ok(value) = HeaderValue::from_str(&bytes.len().to_string()) {
                response.headers_mut().insert(header::CONTENT_LENGTH, value);
            }
            response
        }
        Method::GET => {
            if key.is_empty() {
                return StatusCode::OK.into_response();
            }
            let guard = objects.lock().expect("fake s3 lock");
            let Some(bytes) = guard.get(&key) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            let len = bytes.len();
            let mut response = (StatusCode::OK, bytes.clone()).into_response();
            if let Ok(value) = HeaderValue::from_str(&len.to_string()) {
                response.headers_mut().insert(header::CONTENT_LENGTH, value);
            }
            response
        }
        Method::PUT if !key.is_empty() => {
            objects
                .lock()
                .expect("fake s3 lock")
                .insert(key, body.to_vec());
            StatusCode::OK.into_response()
        }
        Method::DELETE if !key.is_empty() => {
            objects.lock().expect("fake s3 lock").remove(&key);
            StatusCode::NO_CONTENT.into_response()
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn start_fake_s3() -> (String, FakeObjects, tokio::task::JoinHandle<()>) {
    let objects: FakeObjects = Arc::new(Mutex::new(HashMap::new()));
    let router = Router::new()
        .fallback(fake_s3_handler)
        .with_state(Arc::clone(&objects));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral fake S3 port");
    let address = listener.local_addr().expect("fake S3 address");
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{address}"), objects, task)
}

struct Scenario {
    base: String,
    client: Client,
    folder: PathBuf,
    blobs: PathBuf,
    config: HarnessConfig,
    store: Arc<Store>,
    clock: Arc<AtomicI64>,
    org: OrgId,
    conversation: ConversationId,
    disable: Option<oneshot::Sender<()>>,
    fake_s3_task: Option<tokio::task::JoinHandle<()>>,
}

impl Scenario {
    async fn new(
        label: &str,
        fake_s3: Option<(String, FakeObjects, tokio::task::JoinHandle<()>)>,
    ) -> Self {
        static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "poph-public-document-links-{label}-{}-{stamp}-{sequence}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("dados")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("dados");
        config.validate().expect("valid configuration");
        let blobs = config.blobs();

        let clock = Arc::new(AtomicI64::new(1_700_000_000_000));
        let store = Store::open(&config).expect("opens the database");
        let store = {
            let clock = Arc::clone(&clock);
            store.with_clock(Arc::new(move || clock.load(Ordering::SeqCst)))
        };
        let store = Arc::new(store);
        let org = store
            .orgs()
            .create(NewOrg {
                name: "Links Org".to_owned(),
                slug: format!("links-{label}-{sequence}"),
                config_json: String::new(),
            })
            .expect("creates the org")
            .id;
        let agent: AgentId = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Links Agent".to_owned(),
                    slug: "links-agent".to_owned(),
                    ..Default::default()
                },
            )
            .expect("creates the agent")
            .id;
        let conversation = store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: None,
                    channel: "adapter".to_owned(),
                    external_peer: None,
                    target_department: None,
                },
            )
            .expect("creates the conversation")
            .id;

        let mut state = ServerState::new(Arc::clone(&store), config.clone()).expect("server state");
        let fake_s3_task = if let Some((url, _objects, task)) = fake_s3 {
            let s3 = MediaS3Config {
                endpoint: url,
                region: "us-east-1".to_owned(),
                bucket: BUCKET.to_owned(),
                prefix: String::new(),
                path_style: true,
                access_key_env: "POPH_TEST_DOCUMENTS_S3_ACCESS".to_owned(),
                secret_key_env: "POPH_TEST_DOCUMENTS_S3_SECRET".to_owned(),
            };
            let media = MediaStore::s3(
                &s3,
                "test-access",
                Secret::new("test-secret".to_owned()),
                None,
            )
            .expect("fake S3 store");
            state = state.with_media(media);
            Some(task)
        } else {
            None
        };

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = listener.local_addr().expect("local address");
        let (disable, signal) = oneshot::channel();
        tokio::spawn(async move {
            let _ = poph_server::serve_at(listener, state, async {
                let _ = signal.await;
            })
            .await;
        });

        let scenario = Self {
            base: format!("http://{address}"),
            client: Client::builder()
                .timeout(Duration::from_secs(20))
                .build()
                .expect("HTTP client"),
            folder,
            blobs,
            config,
            store,
            clock,
            org,
            conversation,
            disable: Some(disable),
            fake_s3_task,
        };
        scenario.wait_until_up().await;
        scenario
    }

    async fn wait_until_up(&self) {
        let started = Instant::now();
        loop {
            match self
                .client
                .get(format!("{}/healthz", self.base))
                .send()
                .await
            {
                Ok(response) if response.status().is_success() => return,
                _ if started.elapsed() < Duration::from_secs(10) => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                other => panic!("server did not start: {other:?}"),
            }
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    async fn snapshot(&self, path: &str) -> (StatusCode, HeaderMap, Vec<u8>) {
        let response = self.client.get(self.url(path)).send().await.expect("GET");
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.bytes().await.expect("response body").to_vec();
        (status, headers, bytes)
    }

    fn seed_attachment(&self, bytes: &[u8], stored_at: Option<i64>) -> (AttachmentId, String) {
        let sha256 = blob::sha256_hex(bytes);
        let message = self
            .store
            .messages()
            .write_with_attachments(
                self.org,
                NewMessage {
                    conversation_id: self.conversation,
                    direction: Direction::Outbound,
                    role: Role::Assistant,
                    origin: Origin::Agent,
                    author_name: None,
                    text: "document".to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                },
                &[NewChannelAttachment {
                    name: "Proposta.pdf".to_owned(),
                    mime: "application/pdf".to_owned(),
                    size_bytes: bytes.len() as u64,
                    sha256: sha256.clone(),
                    blob_path: format!("{}/{}", self.org, sha256),
                    extracted_text: None,
                    extraction_status: "skipped",
                    stored_at,
                }],
            )
            .expect("message with attachment");
        let attachments = self
            .store
            .messages()
            .attachments(self.org, message.id)
            .expect("message attachments");
        assert_eq!(attachments.len(), 1);
        (attachments[0].id, sha256)
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        if let Some(disable) = self.disable.take() {
            let _ = disable.send(());
        }
        if let Some(task) = self.fake_s3_task.take() {
            task.abort();
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn header_text(headers: &HeaderMap, name: &str) -> String {
    headers
        .get(name)
        .unwrap_or_else(|| panic!("header `{name}` missing"))
        .to_str()
        .expect("ASCII header")
        .to_owned()
}

fn assert_unavailable_headers(headers: &HeaderMap) {
    assert_eq!(header_text(headers, "cache-control"), "no-store");
    assert_eq!(header_text(headers, "x-robots-tag"), "noindex");
    assert_eq!(header_text(headers, "x-content-type-options"), "nosniff");
    assert_eq!(header_text(headers, "referrer-policy"), "no-referrer");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn public_link_serves_pdf_from_local_storage_twice_with_private_headers() {
    let scenario = Scenario::new("local", None).await;
    assert!(
        scenario.config.documents.public_base_url.is_empty(),
        "the route must work without a public base configured"
    );
    let pdf = pdf_bytes();
    blob::write(&scenario.blobs, scenario.org, &pdf).expect("local blob");
    let (attachment, _sha) = scenario.seed_attachment(&pdf, None);
    let created = create_link(&scenario.store, &scenario.config, scenario.org, attachment)
        .expect("creates the link");
    assert_eq!(created.link.org_id, scenario.org);
    assert_eq!(created.link.attachment_id, attachment);
    assert_eq!(created.link.code_hash, hash_code(&created.code));
    assert_eq!(created.link.code_hash.len(), 64);
    assert_ne!(created.link.code_hash, created.code);
    assert_eq!(
        created.link.expires_at - created.link.created_at,
        7 * DAY_MS
    );
    assert_eq!(public_url(&scenario.config, &created.code), None);

    let mut custom = scenario.config.clone();
    custom.documents.link_ttl_days = 3;
    custom.documents.public_base_url = "https://app.example.test/".to_owned();
    let custom_link = create_link(&scenario.store, &custom, scenario.org, attachment)
        .expect("creates the link with the custom validity");
    assert_eq!(
        custom_link.link.expires_at - custom_link.link.created_at,
        3 * DAY_MS
    );
    let expected_url = format!("https://app.example.test/d/{}", custom_link.code);
    assert_eq!(
        public_url(&custom, &custom_link.code).as_deref(),
        Some(expected_url.as_str())
    );

    for attempt in 0..2 {
        let path = format!("/d/{}", created.code);
        let response = scenario
            .client
            .get(scenario.url(&path))
            .send()
            .await
            .expect("GET");
        assert_eq!(response.status(), StatusCode::OK, "attempt {attempt}");
        let headers = response.headers().clone();
        assert_eq!(header_text(&headers, "content-type"), "application/pdf");
        assert_eq!(
            header_text(&headers, "content-length"),
            pdf.len().to_string()
        );
        let disposition = header_text(&headers, "content-disposition");
        assert!(disposition.starts_with("inline;"), "{disposition}");
        assert!(disposition.contains("Proposta.pdf"), "{disposition}");
        assert_unavailable_headers(&headers);
        let bytes = response.bytes().await.expect("body").to_vec();
        assert_eq!(bytes, pdf, "attempt {attempt}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn expired_missing_and_unknown_links_share_the_same_unavailable_page() {
    let scenario = Scenario::new("unavailable", None).await;
    let pdf = pdf_bytes();
    let other_pdf = b"%PDF-1.4\nremoved from storage\n%%EOF\n".to_vec();
    let (missing_attachment, _) = scenario.seed_attachment(&other_pdf, None);
    let missing = create_link(
        &scenario.store,
        &scenario.config,
        scenario.org,
        missing_attachment,
    )
    .expect("link without blob");
    blob::write(&scenario.blobs, scenario.org, &pdf).expect("local blob");
    let (active_attachment, _) = scenario.seed_attachment(&pdf, None);
    let active = create_link(
        &scenario.store,
        &scenario.config,
        scenario.org,
        active_attachment,
    )
    .expect("active link");

    let (status, _, bytes) = scenario.snapshot(&format!("/d/{}", active.code)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, pdf);

    let now = scenario.clock.load(Ordering::SeqCst);
    scenario.clock.store(now + 8 * DAY_MS, Ordering::SeqCst);

    let unknown = generate_code();
    let cases = [
        ("expired", format!("/d/{}", active.code)),
        ("missing file", format!("/d/{}", missing.code)),
        ("unknown", format!("/d/{unknown}")),
        ("malformed", "/d/not-a-real-token".to_owned()),
    ];
    let mut bodies = Vec::new();
    for (label, path) in &cases {
        let (status, headers, body) = scenario.snapshot(path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{label}");
        assert_eq!(
            header_text(&headers, "content-type"),
            "text/html; charset=utf-8",
            "{label}"
        );
        assert_unavailable_headers(&headers);
        let text = String::from_utf8(body.clone()).expect("UTF-8 page");
        assert!(text.contains("Link indispon\u{ed}vel"), "{label}: {text}");
        assert!(text.contains("Link unavailable"), "{label}: {text}");
        bodies.push((label.to_owned(), body));
    }
    for (label, body) in bodies.iter().skip(1) {
        assert_eq!(
            body, &bodies[0].1,
            "the `{label}` page differs from the expired page"
        );
    }
    let page = String::from_utf8(bodies[0].1.clone()).expect("UTF-8 page");
    for secret in [
        scenario.org.to_string(),
        active.code.clone(),
        missing.code.clone(),
        unknown,
        active_attachment.to_string(),
        missing_attachment.to_string(),
    ] {
        assert!(
            !page.contains(&secret),
            "the unavailable page leaks `{secret}`"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn public_link_reads_the_object_from_s3_on_every_access() {
    let (url, objects, task) = start_fake_s3().await;
    let scenario = Scenario::new("s3", Some((url, Arc::clone(&objects), task))).await;
    let pdf = pdf_bytes();
    let (attachment, sha256) =
        scenario.seed_attachment(&pdf, Some(scenario.clock.load(Ordering::SeqCst)));
    let object_key = format!("orgs/{}/attachments/{sha256}", scenario.org);
    objects
        .lock()
        .expect("fake s3 lock")
        .insert(object_key.clone(), pdf.clone());
    let created = create_link(&scenario.store, &scenario.config, scenario.org, attachment)
        .expect("creates the link");

    let path = format!("/d/{}", created.code);
    let (status, headers, bytes) = scenario.snapshot(&path).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(header_text(&headers, "content-type"), "application/pdf");
    assert_unavailable_headers(&headers);
    assert_eq!(bytes, pdf);

    objects.lock().expect("fake s3 lock").remove(&object_key);
    let (status, headers, gone) = scenario.snapshot(&path).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "the object was removed from S3"
    );
    assert_eq!(
        header_text(&headers, "content-type"),
        "text/html; charset=utf-8"
    );
    assert_unavailable_headers(&headers);
    assert!(String::from_utf8_lossy(&gone).contains("Link indispon\u{ed}vel"));

    objects
        .lock()
        .expect("fake s3 lock")
        .insert(object_key, pdf.clone());
    let (status, _, again) = scenario.snapshot(&path).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the object is read again on the next access"
    );
    assert_eq!(again, pdf);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn public_link_rate_limits_access_per_origin() {
    let scenario = Scenario::new("rate-limit", None).await;
    let mut limited = false;
    for _ in 0..(RATE_LIMIT_PER_MINUTE + 10) {
        let code = generate_code();
        let (status, headers, body) = scenario.snapshot(&format!("/d/{code}")).await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            assert_unavailable_headers(&headers);
            let retry_after = header_text(&headers, "retry-after");
            assert!(
                retry_after.parse::<u64>().is_ok_and(|seconds| seconds >= 1),
                "retry-after `{retry_after}`"
            );
            assert_eq!(
                header_text(&headers, "content-type"),
                "text/html; charset=utf-8"
            );
            let text = String::from_utf8_lossy(&body);
            assert!(text.contains("Link indispon\u{ed}vel"), "{text}");
            assert!(text.contains("Link unavailable"), "{text}");
            limited = true;
            break;
        }
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    assert!(
        limited,
        "the origin was not limited after {} accesses",
        RATE_LIMIT_PER_MINUTE
    );
    let other = scenario
        .client
        .get(scenario.url(&format!("/d/{}", generate_code())))
        .header("x-forwarded-for", "198.51.100.7")
        .send()
        .await
        .expect("GET from another origin");
    assert_eq!(
        other.status(),
        StatusCode::NOT_FOUND,
        "another origin keeps its own bucket"
    );
    let spoofed = scenario
        .client
        .get(scenario.url(&format!("/d/{}", generate_code())))
        .header("x-forwarded-for", "not-an-ip")
        .send()
        .await
        .expect("GET with a malformed forwarded address");
    assert_eq!(
        spoofed.status(),
        StatusCode::TOO_MANY_REQUESTS,
        "a malformed forwarded address falls back to the peer origin"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn public_link_code_never_appears_in_logs() {
    let scenario = Scenario::new("logs", None).await;
    let logs = crate::common::logs::captured_info();
    let start = logs.lock().expect("log lock").len();
    let pdf = pdf_bytes();
    blob::write(&scenario.blobs, scenario.org, &pdf).expect("local blob");
    let (attachment, _) = scenario.seed_attachment(&pdf, None);
    let created = create_link(&scenario.store, &scenario.config, scenario.org, attachment)
        .expect("creates the link");
    let unknown = generate_code();
    let (status, _, _) = scenario.snapshot(&format!("/d/{}", created.code)).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = scenario.snapshot(&format!("/d/{unknown}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let captured = {
        let guard = logs.lock().expect("log lock");
        String::from_utf8_lossy(&guard[start..]).into_owned()
    };
    assert!(
        captured.contains("public document link served"),
        "the link log was not captured: {captured}"
    );
    assert!(
        !captured.contains(&created.code),
        "the token code appeared in the log: {captured}"
    );
    assert!(
        !captured.contains(&unknown),
        "the unknown token code appeared in the log: {captured}"
    );
    assert!(
        !captured.contains(&created.link.code_hash),
        "the token hash appeared in the log: {captured}"
    );
}
