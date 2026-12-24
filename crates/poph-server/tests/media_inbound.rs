#[path = "support/evolution_multipart.rs"]
mod evolution_multipart;

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use base64::Engine as _;
use evolution_multipart::evolution_body;
use poph_agent::Backoff;
use poph_agent::locales::RuntimeText;
use poph_agent::message_content::{self, ImageMode, RenderOptions};
use poph_core::llm::Part;
use poph_evolution::client::MEDIA_DOWNLOAD_TIMEOUT;
use poph_evolution::{ATTACHMENT_CAP, ConfigEvolution, EvolutionClient, SECRET_HEADER};
use poph_files::FileConfig;
use poph_media::{MediaStore, S3Client};
use poph_server::ServerState;
use poph_server::evolution::EvolutionChannel;
use poph_server::media_download;
use poph_server::media_sync::{self, MediaSyncReport, PENDING_BATCH};
use poph_server::whatsapp_output::{WhatsAppOutput, WhatsAppOutputOptions};
use poph_store::{
    NewAgent, NewAttachmentFile, NewChannelAttachment, NewChannelInboxItem, NewConversation,
    NewInternalConversation, NewOrg, NewOutboxItem, OutboxItem, OutboxState, Page,
    PendingMediaMetadata, Store,
};
use poph_types::config::{
    EvolutionConfig, EvolutionInstanceConfig, GlobalTokenConfig, MediaBackend, MediaS3Config,
};
use poph_types::{
    ConversationId, HarnessConfig, IntegrationId, MessageId, OrgId, PromptLocale, Registry, Secret,
    TurnId, UnsupportedContent,
};
use rand_core::OsRng;
use reqwest::Client;
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tracing_subscriber::fmt::MakeWriter;

const WEBHOOK_SECRET: &str = "media-webhook-secret-test";
const EVOLUTION_KEY: &str = "media-evolution-key-test";
const GLOBAL_TOKEN: &str = "pophg_media-inbound-test";
const PHONE: &str = "5511000000000";
const LID: &str = "100000000000001@lid";
const PNG_BASE64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
const GIF_FRAME_CONTEXT_EN: &str =
    "The customer sent a GIF. Only the first frame of the GIF is shown in this image.";

fn gif_playback_mp4() -> Vec<u8> {
    include_bytes!("../../poph-files/tests/fixtures/gif-playback.mp4").to_vec()
}

fn gif_first_frame() -> Vec<u8> {
    include_bytes!("../../poph-files/tests/fixtures/gif-first-frame.gif").to_vec()
}

fn png_bytes() -> Vec<u8> {
    base64::engine::general_purpose::STANDARD
        .decode(PNG_BASE64)
        .expect("PNG fixture")
}

fn pdf_bytes() -> Vec<u8> {
    b"%PDF-1.4\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>\n%%EOF\n".to_vec()
}

fn audio_bytes() -> Vec<u8> {
    include_bytes!("../../poph-files/tests/fixtures/teste-AB-voz.ogg").to_vec()
}

fn video_bytes() -> Vec<u8> {
    b"\x00\x00\x00\x18ftypmp42\x00\x00\x00\x00mp42isom".to_vec()
}

fn real_extractor_path() -> PathBuf {
    let mut candidates = Vec::new();
    if let Ok(target) = std::env::var("CARGO_TARGET_DIR") {
        candidates.push(PathBuf::from(target).join("debug").join("poph-extractor"));
    }
    if let Ok(executable) = std::env::current_exe()
        && let Some(folder) = executable.parent()
    {
        candidates.push(folder.join("poph-extractor"));
        if let Some(profile) = folder.parent() {
            candidates.push(profile.join("poph-extractor"));
        }
    }
    if let Some(manifest) = option_env!("CARGO_MANIFEST_DIR")
        && let Some(root) = Path::new(manifest).ancestors().nth(2)
    {
        candidates.push(root.join("target").join("debug").join("poph-extractor"));
    }
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .unwrap_or_else(|| {
            panic!(
                "poph-extractor binary not found; build the poph-files crate before running this test"
            )
        })
}

fn build_pdf(content_len: usize) -> Vec<u8> {
    let header = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n";
    let obj1 = b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n";
    let obj2 = b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n";
    let obj3 = b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << >> /Contents 4 0 R >>\nendobj\n";
    let base = b"q\nQ\n";
    let mut line = Vec::with_capacity(79);
    line.extend_from_slice(b"% ");
    line.extend_from_slice(&[b'A'; 76]);
    line.push(b'\n');
    let count = content_len.saturating_sub(base.len()) / line.len();
    let mut content = Vec::with_capacity(content_len);
    content.extend_from_slice(base);
    for _ in 0..count {
        content.extend_from_slice(&line);
    }
    content.resize(content_len, b' ');
    let mut stream = format!("4 0 obj\n<< /Length {content_len} >>\nstream\n").into_bytes();
    stream.extend_from_slice(&content);
    stream.extend_from_slice(b"\nendstream\nendobj\n");
    let parts = vec![obj1.to_vec(), obj2.to_vec(), obj3.to_vec(), stream];
    let mut out = Vec::new();
    out.extend_from_slice(header);
    let mut offsets = Vec::new();
    for part in &parts {
        offsets.push(out.len());
        out.extend_from_slice(part);
    }
    let xref_pos = out.len();
    out.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n").as_bytes(),
    );
    out
}

fn exact_pdf(target: usize) -> Vec<u8> {
    let mut content_len: i64 = 1024;
    for _ in 0..16 {
        let data = build_pdf(content_len as usize);
        let diff = target as i64 - data.len() as i64;
        if diff == 0 {
            return data;
        }
        content_len += diff;
        assert!(content_len >= 0, "could not build exact-size PDF");
    }
    panic!("could not build exact-size PDF of {target} bytes");
}

fn base64_of(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("argon2 hash")
        .to_string()
}

fn global_token_hash() -> String {
    static HASH: OnceLock<String> = OnceLock::new();
    HASH.get_or_init(|| hash_argon2(GLOBAL_TOKEN)).clone()
}

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0)
}

#[derive(Clone)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Capture {
    type Writer = Capture;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

fn captured_logs() -> Arc<Mutex<Vec<u8>>> {
    static LOGS: OnceLock<Arc<Mutex<Vec<u8>>>> = OnceLock::new();
    LOGS.get_or_init(|| {
        let buffer = Arc::new(Mutex::new(Vec::new()));
        let _ = tracing_subscriber::fmt()
            .with_writer(Capture(Arc::clone(&buffer)))
            .with_ansi(false)
            .with_max_level(tracing::Level::DEBUG)
            .try_init();
        buffer
    })
    .clone()
}

fn log_text() -> String {
    String::from_utf8_lossy(&captured_logs().lock().unwrap()).into_owned()
}

type FakeResponse = (u16, Value);

type DownloadSequence = VecDeque<FakeResponse>;

type DownloadHold = (String, Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>);

#[derive(Clone)]
struct FakeEvolution {
    responses: Arc<Mutex<HashMap<String, FakeResponse>>>,
    sequences: Arc<Mutex<HashMap<String, DownloadSequence>>>,
    download_ids: Arc<Mutex<Vec<String>>>,
    downloads: Arc<AtomicUsize>,
    sent_media: Arc<Mutex<Vec<Value>>>,
    gate: Arc<Mutex<Option<DownloadHold>>>,
}

impl FakeEvolution {
    fn new() -> Self {
        Self {
            responses: Arc::new(Mutex::new(HashMap::new())),
            sequences: Arc::new(Mutex::new(HashMap::new())),
            download_ids: Arc::new(Mutex::new(Vec::new())),
            downloads: Arc::new(AtomicUsize::new(0)),
            sent_media: Arc::new(Mutex::new(Vec::new())),
            gate: Arc::new(Mutex::new(None)),
        }
    }

    fn respond(&self, id: &str, status: u16, body: Value) {
        self.responses
            .lock()
            .unwrap()
            .insert(id.to_owned(), (status, body));
    }

    fn respond_sequence(&self, id: &str, steps: Vec<(u16, Value)>) {
        self.sequences
            .lock()
            .unwrap()
            .insert(id.to_owned(), steps.into());
    }

    fn hold_download(&self, id: &str) -> (Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>) {
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        *self.gate.lock().unwrap() =
            Some((id.to_owned(), Arc::clone(&entered), Arc::clone(&release)));
        (entered, release)
    }

    fn download_calls(&self) -> usize {
        self.downloads.load(Ordering::SeqCst)
    }

    fn download_ids(&self) -> Vec<String> {
        self.download_ids.lock().unwrap().clone()
    }

    fn sent(&self) -> Vec<Value> {
        self.sent_media.lock().unwrap().clone()
    }
}

async fn evolution_download(
    State(fake): State<FakeEvolution>,
    AxumPath(_instance): AxumPath<String>,
    axum::Json(body): axum::Json<Value>,
) -> (StatusCode, axum::Json<Value>) {
    fake.downloads.fetch_add(1, Ordering::SeqCst);
    let id = body["message"]["key"]["id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    fake.download_ids.lock().unwrap().push(id.clone());
    let gate = {
        let mut guard = fake.gate.lock().unwrap();
        match guard.as_ref() {
            Some((expected, _, _)) if expected == &id => {
                guard.take().map(|(_, entered, release)| (entered, release))
            }
            _ => None,
        }
    };
    if let Some((entered, release)) = gate {
        entered.notify_one();
        release.notified().await;
    }
    let next = {
        let mut sequences = fake.sequences.lock().unwrap();
        sequences.get_mut(&id).and_then(VecDeque::pop_front)
    };
    let response = next.or_else(|| fake.responses.lock().unwrap().get(&id).cloned());
    match response {
        Some((status, body)) => (
            StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            axum::Json(body),
        ),
        None => (
            StatusCode::NOT_FOUND,
            axum::Json(
                json!({"status": 404, "error": "Not Found", "message": "Message not found"}),
            ),
        ),
    }
}

async fn evolution_send_media(
    State(fake): State<FakeEvolution>,
    AxumPath(_instance): AxumPath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> (StatusCode, axum::Json<Value>) {
    fake.sent_media
        .lock()
        .unwrap()
        .push(evolution_body(&headers, &body));
    (
        StatusCode::CREATED,
        axum::Json(json!({"key": {"id": "MSG-OUT-1"}})),
    )
}

async fn start_fake_evolution(fake: FakeEvolution) -> (String, tokio::task::JoinHandle<()>) {
    let router = Router::new()
        .route(
            "/chat/getBase64FromMediaMessage/{instance}",
            post(evolution_download),
        )
        .route("/message/sendMedia/{instance}", post(evolution_send_media))
        .with_state(fake);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral fake Evolution port");
    let address = listener.local_addr().expect("fake Evolution address");
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{address}"), task)
}

#[derive(Clone)]
struct S3TestEnv {
    endpoint: String,
    region: String,
    bucket: String,
    access_key: String,
    secret_key: String,
}

fn load_s3_env() -> Option<S3TestEnv> {
    let endpoint = std::env::var("POPH_TEST_S3_ENDPOINT").ok();
    let region = std::env::var("POPH_TEST_S3_REGION").ok();
    let bucket = std::env::var("POPH_TEST_S3_BUCKET").ok();
    let access_key = std::env::var("POPH_TEST_S3_ACCESS_KEY").ok();
    let secret_key = std::env::var("POPH_TEST_S3_SECRET_KEY").ok();
    let complete = [
        endpoint.as_deref(),
        region.as_deref(),
        bucket.as_deref(),
        access_key.as_deref(),
        secret_key.as_deref(),
    ]
    .iter()
    .all(|value| value.is_some_and(|text| !text.trim().is_empty()));
    if !complete {
        eprintln!("SKIPPED: MinIO test bucket environment POPH_TEST_S3_* is not set");
        return None;
    }
    Some(S3TestEnv {
        endpoint: endpoint.expect("endpoint"),
        region: region.expect("region"),
        bucket: bucket.expect("bucket"),
        access_key: access_key.expect("access key"),
        secret_key: secret_key.expect("secret key"),
    })
}

fn s3_config(env: &S3TestEnv, prefix: &str) -> MediaS3Config {
    MediaS3Config {
        endpoint: env.endpoint.clone(),
        region: env.region.clone(),
        bucket: env.bucket.clone(),
        prefix: prefix.to_owned(),
        path_style: true,
        access_key_env: "POPH_TEST_S3_ACCESS_KEY".to_owned(),
        secret_key_env: "POPH_TEST_S3_SECRET_KEY".to_owned(),
    }
}

fn s3_client(env: &S3TestEnv) -> S3Client {
    S3Client::new(
        &s3_config(env, ""),
        env.access_key.clone(),
        Secret::new(env.secret_key.clone()),
    )
    .expect("S3 client")
}

fn fresh_prefix(tag: &str) -> String {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let index = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!(
        "it-arq05-{tag}-{}-{}-{index}/",
        std::process::id(),
        now_nanos()
    )
}

async fn cleanup_prefix(env: &S3TestEnv, prefix: &str) {
    let client = s3_client(env);
    let mut continuation = None;
    let mut keys = Vec::new();
    loop {
        let Ok(page) = client.list_objects(prefix, continuation.as_deref()).await else {
            return;
        };
        keys.extend(page.objects.into_iter().map(|object| object.key));
        match page.next_continuation {
            Some(token) if !token.is_empty() => continuation = Some(token),
            _ => break,
        }
    }
    for key in keys {
        let _ = client.delete_object(&key).await;
    }
}

struct ToggleProxy {
    port: u16,
    up: Arc<AtomicBool>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for ToggleProxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn start_toggle_proxy(upstream: &str) -> ToggleProxy {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("proxy port");
    let port = listener.local_addr().expect("proxy address").port();
    let up = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&up);
    let upstream = upstream
        .strip_prefix("http://")
        .or_else(|| upstream.strip_prefix("https://"))
        .unwrap_or(upstream)
        .trim_end_matches('/')
        .to_owned();
    let task = tokio::spawn(async move {
        loop {
            let Ok((mut inbound, _)) = listener.accept().await else {
                break;
            };
            if !flag.load(Ordering::SeqCst) {
                drop(inbound);
                continue;
            }
            let upstream = upstream.clone();
            tokio::spawn(async move {
                if let Ok(mut outbound) = tokio::net::TcpStream::connect(&upstream).await {
                    let _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound).await;
                }
            });
        }
    });
    ToggleProxy { port, up, task }
}

#[derive(Clone)]
struct FakeObject {
    bytes: Vec<u8>,
    last_modified: String,
}

#[derive(Default)]
struct FakeS3State {
    up: bool,
    fail_next_put: bool,
    objects: HashMap<String, FakeObject>,
    puts: Vec<(String, Vec<u8>)>,
    deletes: Vec<String>,
    prefixes: Vec<String>,
}

#[derive(Clone)]
struct FakeS3 {
    bucket: String,
    state: Arc<Mutex<FakeS3State>>,
}

impl FakeS3 {
    fn new(bucket: &str) -> Self {
        Self {
            bucket: bucket.to_owned(),
            state: Arc::new(Mutex::new(FakeS3State {
                up: true,
                ..FakeS3State::default()
            })),
        }
    }

    fn insert(&self, key: &str, bytes: &[u8], last_modified: &str) {
        self.state.lock().unwrap().objects.insert(
            key.to_owned(),
            FakeObject {
                bytes: bytes.to_vec(),
                last_modified: last_modified.to_owned(),
            },
        );
    }

    fn set_up(&self, up: bool) {
        self.state.lock().unwrap().up = up;
    }

    fn fail_next_put(&self) {
        self.state.lock().unwrap().fail_next_put = true;
    }

    fn puts(&self) -> Vec<(String, Vec<u8>)> {
        self.state.lock().unwrap().puts.clone()
    }

    fn deletes(&self) -> Vec<String> {
        self.state.lock().unwrap().deletes.clone()
    }

    fn prefixes(&self) -> Vec<String> {
        self.state.lock().unwrap().prefixes.clone()
    }

    fn keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = self.state.lock().unwrap().objects.keys().cloned().collect();
        keys.sort();
        keys
    }
}

async fn fake_s3_handler(
    State(fake): State<FakeS3>,
    method: Method,
    uri: Uri,
    body: Bytes,
) -> Response {
    let path = uri.path().trim_start_matches('/');
    let query = uri.query().unwrap_or("");
    let bucket_prefix = format!("{}/", fake.bucket);
    let rest = path.strip_prefix(&bucket_prefix).unwrap_or("").to_owned();
    {
        let mut state = fake.state.lock().unwrap();
        if !state.up {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        if method == Method::HEAD {
            if rest.is_empty() {
                return StatusCode::OK.into_response();
            }
            return match state.objects.get(&rest) {
                Some(object) => {
                    let mut response = StatusCode::OK.into_response();
                    if let Ok(length) = HeaderValue::from_str(&object.bytes.len().to_string()) {
                        response
                            .headers_mut()
                            .insert(header::CONTENT_LENGTH, length);
                    }
                    response
                }
                None => StatusCode::NOT_FOUND.into_response(),
            };
        }
        if method == Method::PUT && !rest.is_empty() {
            if state.fail_next_put {
                state.fail_next_put = false;
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
            let bytes = body.to_vec();
            state.puts.push((rest.clone(), bytes.clone()));
            state.objects.insert(
                rest,
                FakeObject {
                    bytes,
                    last_modified: "2026-12-14T12:00:00.000Z".to_owned(),
                },
            );
            return StatusCode::OK.into_response();
        }
        if method == Method::GET && rest.is_empty() {
            let prefix = query_value(query, "prefix").unwrap_or_default();
            state.prefixes.push(prefix.clone());
            let mut xml = String::from(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?><ListBucketResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">",
            );
            xml.push_str(&format!(
                "<Name>{}</Name><Prefix>{}</Prefix><KeyCount>0</KeyCount><MaxKeys>1000</MaxKeys><IsTruncated>false</IsTruncated>",
                fake.bucket, prefix
            ));
            let mut entries: Vec<(&String, &FakeObject)> = state
                .objects
                .iter()
                .filter(|(key, _)| key.starts_with(&prefix))
                .collect();
            entries.sort_by(|left, right| left.0.cmp(right.0));
            for (key, object) in entries {
                xml.push_str(&format!(
                    "<Contents><Key>{}</Key><LastModified>{}</LastModified><Size>{}</Size><StorageClass>STANDARD</StorageClass></Contents>",
                    key,
                    object.last_modified,
                    object.bytes.len()
                ));
            }
            xml.push_str("</ListBucketResult>");
            return (
                StatusCode::OK,
                [(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/xml"),
                )],
                xml,
            )
                .into_response();
        }
        if method == Method::DELETE && !rest.is_empty() {
            state.deletes.push(rest.clone());
            state.objects.remove(&rest);
            return StatusCode::NO_CONTENT.into_response();
        }
    }
    StatusCode::NOT_FOUND.into_response()
}

async fn start_fake_s3(bucket: &str) -> (String, FakeS3, tokio::task::JoinHandle<()>) {
    let fake = FakeS3::new(bucket);
    let router = Router::new()
        .fallback(fake_s3_handler)
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral fake S3 port");
    let address = listener.local_addr().expect("fake S3 address");
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{address}"), fake, task)
}

fn query_value(query: &str, name: &str) -> Option<String> {
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if percent_decode(key) == name {
            return Some(percent_decode(value));
        }
    }
    None
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) =
                (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
        {
            out.push(high * 16 + low);
            index += 3;
            continue;
        }
        if bytes[index] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[index]);
        }
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

struct Scenario {
    base: String,
    client: Client,
    folder: PathBuf,
    blobs: PathBuf,
    config: HarnessConfig,
    files: FileConfig,
    channels: Vec<EvolutionChannel>,
    store: Arc<Store>,
    clock: Option<Arc<AtomicI64>>,
    state: ServerState,
    org: OrgId,
    fake: FakeEvolution,
    disable: Option<oneshot::Sender<()>>,
    serve_task: Option<tokio::task::JoinHandle<()>>,
    evo_task: Option<tokio::task::JoinHandle<()>>,
    fake_s3: Option<FakeS3>,
    fake_s3_task: Option<tokio::task::JoinHandle<()>>,
    proxy: Option<ToggleProxy>,
}

#[derive(Debug)]
struct WebhookResponse {
    status: StatusCode,
    body: Value,
    raw: String,
}

impl Scenario {
    async fn disk(label: &str, limit: u64) -> Self {
        Self::new_inner(label, limit, None, false, None, None).await
    }

    async fn disk_with_clock(label: &str, limit: u64, start_ms: i64) -> Self {
        let clock = Arc::new(AtomicI64::new(start_ms));
        Self::new_inner(label, limit, None, false, None, Some(clock)).await
    }

    async fn s3(label: &str, limit: u64, env: &S3TestEnv, prefix: &str, via_proxy: bool) -> Self {
        let (endpoint, proxy) = if via_proxy {
            let proxy = start_toggle_proxy(&env.endpoint).await;
            (format!("http://127.0.0.1:{}", proxy.port), Some(proxy))
        } else {
            (env.endpoint.clone(), None)
        };
        let setup = Some((env, prefix, endpoint));
        let mut scenario = Self::new_inner(label, limit, setup, false, None, None).await;
        scenario.proxy = proxy;
        scenario
    }

    async fn fake_s3(label: &str, limit: u64) -> Self {
        let (url, fake, task) = start_fake_s3("test-bucket").await;
        let mut scenario =
            Self::new_inner(label, limit, None, false, Some((url, fake.clone())), None).await;
        scenario.fake_s3 = Some(fake);
        scenario.fake_s3_task = Some(task);
        scenario
    }

    async fn new_inner(
        label: &str,
        limit: u64,
        s3_setup: Option<(&S3TestEnv, &str, String)>,
        real_extractor: bool,
        fake_s3_setup: Option<(String, FakeS3)>,
        clock: Option<Arc<AtomicI64>>,
    ) -> Self {
        captured_logs();
        let folder = std::env::temp_dir().join(format!(
            "poph-media-inbound-{label}-{}-{}",
            std::process::id(),
            now_nanos()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("dados")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("dados");
        config.server.port = 7480;
        config.media.max_file_bytes = limit;
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "test".to_owned(),
            hash: global_token_hash(),
        }];
        if let Some((env, prefix, endpoint)) = &s3_setup {
            config.media.backend = MediaBackend::S3;
            config.media.s3 = Some(MediaS3Config {
                endpoint: endpoint.clone(),
                region: env.region.clone(),
                bucket: env.bucket.clone(),
                prefix: (*prefix).to_owned(),
                path_style: true,
                access_key_env: "POPH_TEST_S3_ACCESS_KEY".to_owned(),
                secret_key_env: "POPH_TEST_S3_SECRET_KEY".to_owned(),
            });
        }
        config.validate().expect("valid configuration");
        let blobs = config.blobs();

        let store = Store::open(&config).expect("opens the database");
        let store = match clock.as_ref() {
            Some(clock) => {
                let clock = Arc::clone(clock);
                store.with_clock(Arc::new(move || clock.load(Ordering::SeqCst)))
            }
            None => store,
        };
        let store = Arc::new(store);
        let org = store
            .orgs()
            .create(NewOrg {
                name: "Media Org".to_owned(),
                slug: "media-org".to_owned(),
                config_json: String::new(),
            })
            .expect("creates the org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Media Agent".to_owned(),
                    slug: "media-agent".to_owned(),
                    ..Default::default()
                },
            )
            .expect("creates the agent")
            .id;
        let integration: IntegrationId = store
            .create_integration(org, agent, "whatsapp".to_owned(), "active".to_owned())
            .expect("creates the integration")
            .id
            .parse()
            .expect("integration id");

        let fake = FakeEvolution::new();
        let (url_evo, evo_task) = start_fake_evolution(fake.clone()).await;
        let client = EvolutionClient::new(
            ConfigEvolution::new(url_evo, "loja", Secret::new(EVOLUTION_KEY.to_owned()))
                .expect("fake Evolution configuration")
                .with_retry_delay(Duration::ZERO),
        )
        .expect("fake Evolution client");
        let channels = vec![EvolutionChannel {
            org,
            instance: "loja".to_owned(),
            integration,
            secret: Some(Secret::new(WEBHOOK_SECRET.to_owned())),
            client: Some(client),
            attachment_limit: limit,
        }];

        let extractor = if real_extractor {
            real_extractor_path()
        } else {
            let script = folder.join("fake-extractor.sh");
            fs::write(
                &script,
                "#!/bin/sh\ncat >/dev/null\nprintf '{\"ok\":true,\"text\":\"\"}'\n",
            )
            .expect("extractor script");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mut permissions = fs::metadata(&script)
                    .expect("extractor metadata")
                    .permissions();
                permissions.set_mode(0o755);
                fs::set_permissions(&script, permissions).expect("extractor permissions");
            }
            script
        };
        let mut files = FileConfig::default(&blobs);
        files.extractor_path = Some(extractor);
        let media_override = fake_s3_setup.as_ref().map(|(url, _)| {
            MediaStore::s3(
                &MediaS3Config {
                    endpoint: url.clone(),
                    region: "us-east-1".to_owned(),
                    bucket: "test-bucket".to_owned(),
                    prefix: String::new(),
                    path_style: true,
                    access_key_env: "UNUSED_ACCESS".to_owned(),
                    secret_key_env: "UNUSED_SECRET".to_owned(),
                },
                "test-access",
                Secret::new("test-secret".to_owned()),
                None,
            )
            .expect("fake S3 media store")
        });

        let saved_config = config.clone();
        let saved_files = files.clone();
        let saved_channels = channels.clone();
        let mut state = ServerState::new(Arc::clone(&store), config)
            .expect("server state")
            .with_evolution_channels(channels)
            .with_files(files);
        if let Some(media) = media_override {
            state = state.with_media(media);
        }
        let server_state = state.clone();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = listener.local_addr().expect("local address");
        let (disable, signal) = oneshot::channel();
        let serve_task = tokio::spawn(async move {
            let _ = poph_server::serve_at(listener, server_state, async {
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
            config: saved_config,
            files: saved_files,
            channels: saved_channels,
            store,
            clock,
            state,
            org,
            fake,
            disable: Some(disable),
            serve_task: Some(serve_task),
            evo_task: Some(evo_task),
            fake_s3: None,
            fake_s3_task: None,
            proxy: None,
        };
        scenario.wait_until_up().await;
        scenario
    }

    async fn restart_server(&mut self) {
        self.stop_server().await;
        self.start_server().await;
    }

    async fn stop_server(&mut self) {
        if let Some(disable) = self.disable.take() {
            let _ = disable.send(());
        }
        if let Some(task) = self.serve_task.take() {
            let _ = task.await;
        }
    }

    async fn start_server(&mut self) {
        let state = ServerState::new(Arc::clone(&self.store), self.config.clone())
            .expect("server state")
            .with_evolution_channels(self.channels.clone())
            .with_files(self.files.clone());
        let server_state = state.clone();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = listener.local_addr().expect("local address");
        let (disable, signal) = oneshot::channel();
        self.serve_task = Some(tokio::spawn(async move {
            let _ = poph_server::serve_at(listener, server_state, async {
                let _ = signal.await;
            })
            .await;
        }));
        self.disable = Some(disable);
        self.base = format!("http://{address}");
        self.client = Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .expect("HTTP client");
        self.state = state;
        self.wait_until_up().await;
    }

    fn set_clock(&self, ms: i64) {
        if let Some(clock) = self.clock.as_ref() {
            clock.store(ms, Ordering::SeqCst);
        }
    }

    fn force_retry_now(&self, message: MessageId) {
        let connection =
            rusqlite::Connection::open(self.store.harness_path()).expect("opens database");
        connection
            .execute(
                "UPDATE attachments SET download_next_attempt_at = 0
                  WHERE org_id = ?1 AND message_id = ?2",
                rusqlite::params![self.org.to_string(), message.to_string()],
            )
            .expect("forces the retry time");
    }

    fn seed_pending_attachments(&self, external_id: &str, prefix: &str, count: usize) -> MessageId {
        let integration = self.channels[0].integration;
        let attachments = (0..count)
            .map(|index| NewChannelAttachment {
                name: format!("{prefix}-{index}.jpg"),
                mime: "image/jpeg".to_owned(),
                size_bytes: 0,
                sha256: String::new(),
                blob_path: String::new(),
                extracted_text: None,
                extraction_status: "pending",
                stored_at: None,
            })
            .collect();
        let received = self
            .store
            .inbox()
            .receive_from_channel(
                self.org,
                NewChannelInboxItem {
                    integration_id: integration,
                    channel: "whatsapp".to_owned(),
                    external_id: external_id.to_owned(),
                    peer: PHONE.to_owned(),
                    event_json: "{}".to_owned(),
                    text: "seeded".to_owned(),
                    attachments,
                    customer_name: None,
                },
            )
            .expect("seeds the pending attachments");
        received.message.id
    }

    fn seed_pending_media(
        &self,
        external_id: &str,
        name: &str,
        mime: &str,
        metadata: PendingMediaMetadata,
    ) -> MessageId {
        let integration = self.channels[0].integration;
        let received = self
            .store
            .inbox()
            .receive_from_channel_with_media(
                self.org,
                NewChannelInboxItem {
                    integration_id: integration,
                    channel: "whatsapp".to_owned(),
                    external_id: external_id.to_owned(),
                    peer: PHONE.to_owned(),
                    event_json: "{}".to_owned(),
                    text: "seeded".to_owned(),
                    attachments: vec![NewChannelAttachment {
                        name: name.to_owned(),
                        mime: mime.to_owned(),
                        size_bytes: 0,
                        sha256: String::new(),
                        blob_path: String::new(),
                        extracted_text: None,
                        extraction_status: "pending",
                        stored_at: None,
                    }],
                    customer_name: None,
                },
                Some(metadata),
            )
            .expect("seeds a pending media message");
        received.message.id
    }

    async fn wait_until_up(&self) {
        for _ in 0..500 {
            if let Ok(response) = self
                .client
                .get(format!("{}/healthz", self.base))
                .send()
                .await
                && response.status().is_success()
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("server did not start");
    }

    async fn deliver(&self, body: Value) -> WebhookResponse {
        let response = self
            .client
            .post(format!("{}/webhook/evolution/{}/loja", self.base, self.org))
            .header(SECRET_HEADER, WEBHOOK_SECRET)
            .json(&body)
            .send()
            .await
            .expect("webhook response");
        let status = response.status();
        let raw = response.text().await.expect("webhook body");
        let body = serde_json::from_str(&raw).unwrap_or(Value::Null);
        WebhookResponse { status, body, raw }
    }

    fn first_conversation(&self) -> ConversationId {
        self.store
            .conversations()
            .list(
                self.org,
                None,
                Page {
                    after: None,
                    limit: 10,
                },
            )
            .expect("lists conversations")[0]
            .id
    }

    fn attachments(&self, message: MessageId) -> Vec<poph_store::AttachmentRecord> {
        self.store
            .messages()
            .attachments(self.org, message)
            .expect("lists attachments")
    }

    async fn wait_attachments(
        &self,
        message: MessageId,
        expected: impl Fn(&[poph_store::AttachmentRecord]) -> bool,
    ) -> Vec<poph_store::AttachmentRecord> {
        for _ in 0..3000 {
            let attachments = self.attachments(message);
            if expected(&attachments) {
                return attachments;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!(
            "attachments did not reach the expected state: {:?}",
            self.attachments(message)
        );
    }

    async fn wait_ready(&self, message: MessageId) -> poph_store::AttachmentRecord {
        let attachments = self
            .wait_attachments(message, |items| {
                items.len() == 1 && items[0].media_state == "ready"
            })
            .await;
        attachments[0].clone()
    }

    async fn wait_failed(&self, message: MessageId, reason: &str) -> poph_store::AttachmentRecord {
        let attachments = self
            .wait_attachments(message, |items| {
                items.len() == 1
                    && items[0].media_state == "failed"
                    && items[0].media_reason.as_deref() == Some(reason)
            })
            .await;
        attachments[0].clone()
    }

    async fn wait_downloads(&self, minimum: usize) {
        for _ in 0..500 {
            if self.fake.download_calls() >= minimum {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!(
            "download calls stayed at {}; expected at least {minimum}",
            self.fake.download_calls()
        );
    }

    fn render_assistant_message(&self, message: MessageId) -> message_content::RenderedMessage {
        let stored = self
            .store
            .messages()
            .get(self.org, self.first_conversation(), message)
            .expect("reads message");
        let options = RenderOptions::prompt(PromptLocale::En, Some(&self.files), ImageMode::Send);
        message_content::render_message(&self.store, self.org, &stored, &options)
    }

    fn message_text(&self, message: MessageId) -> String {
        self.store
            .messages()
            .get(self.org, self.first_conversation(), message)
            .expect("reads message")
            .text
    }

    fn count(&self, sql: &str) -> i64 {
        rusqlite::Connection::open(self.store.harness_path())
            .expect("opens database check")
            .query_row(sql, [], |row| row.get(0))
            .expect("count query")
    }

    async fn messages_api(&self, conversation: ConversationId) -> (StatusCode, String) {
        let response = self
            .client
            .get(format!(
                "{}/admin/v1/orgs/{}/conversations/{}/messages",
                self.base, self.org, conversation
            ))
            .bearer_auth(GLOBAL_TOKEN)
            .send()
            .await
            .expect("messages API");
        let status = response.status();
        let raw = response.text().await.expect("messages body");
        (status, raw)
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        if let Some(disable) = self.disable.take() {
            let _ = disable.send(());
        }
        if let Some(task) = self.serve_task.take() {
            task.abort();
        }
        if let Some(task) = self.evo_task.take() {
            task.abort();
        }
        if let Some(task) = self.fake_s3_task.take() {
            task.abort();
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn image_event(id: &str, caption: &str) -> Value {
    json!({
        "event": "messages.upsert",
        "instance": "loja",
        "apikey": EVOLUTION_KEY,
        "data": {
            "key": {"id": id, "remoteJid": format!("{PHONE}@s.whatsapp.net"), "fromMe": false},
            "pushName": "Test Customer",
            "messageType": "imageMessage",
            "message": {"imageMessage": {
                "mimetype": "image/png",
                "caption": caption,
                "url": "https://mmg.whatsapp.net/v/t62.7118-24/secret-url",
                "directPath": "/v/t62.7118-24/secret-direct-path",
                "mediaKey": "secret-media-key-value",
                "jpegThumbnail": "c2VjcmV0LXRodW1ibmFpbA==",
            }},
            "messageTimestamp": 1795177000
        }
    })
}

fn lid_image_event(id: &str, caption: &str) -> Value {
    json!({
        "event": "messages.upsert",
        "instance": "loja",
        "apikey": EVOLUTION_KEY,
        "data": {
            "key": {"id": id, "remoteJid": LID, "fromMe": false},
            "pushName": "Test Customer",
            "messageType": "imageMessage",
            "message": {"imageMessage": {
                "mimetype": "image/png",
                "caption": caption,
                "url": "https://mmg.whatsapp.net/v/t62.7118-24/secret-url",
                "directPath": "/v/t62.7118-24/secret-direct-path",
                "mediaKey": "secret-media-key-value",
                "jpegThumbnail": "c2VjcmV0LXRodW1ibmFpbA==",
            }},
            "messageTimestamp": 1795177000
        }
    })
}

fn document_event(id: &str, mimetype: &str, name: &str, caption: &str) -> Value {
    json!({
        "event": "messages.upsert",
        "instance": "loja",
        "apikey": EVOLUTION_KEY,
        "data": {
            "key": {"id": id, "remoteJid": format!("{PHONE}@s.whatsapp.net"), "fromMe": false},
            "pushName": "Test Customer",
            "messageType": "documentMessage",
            "message": {"documentMessage": {
                "mimetype": mimetype,
                "fileName": name,
                "caption": caption,
                "url": "https://mmg.whatsapp.net/v/t62.7118-24/secret-url",
                "directPath": "/v/t62.7118-24/secret-direct-path",
                "mediaKey": "secret-media-key-value",
            }},
            "messageTimestamp": 1795177000
        }
    })
}

fn response_message(response: &WebhookResponse) -> MessageId {
    response.body["message_id"]
        .as_str()
        .expect("message id in response")
        .parse()
        .expect("message id")
}

fn forbidden_values() -> [&'static str; 6] {
    [
        "whatsapp.net",
        "mmg.",
        "directPath",
        "mediaKey",
        "secret-media-key-value",
        "secret-direct-path",
    ]
}

fn evolution_media_failure(message: &str) -> (u16, Value) {
    (
        400,
        json!({
            "status": 400,
            "error": "Bad Request",
            "response": {"message": [message]},
        }),
    )
}

fn device_media_event(id: &str, key: &str, mime: &str, extra: Value) -> Value {
    let mut content = json!({"mimetype": mime});
    if let Some(object) = content.as_object_mut()
        && let Some(extra) = extra.as_object()
    {
        for (name, value) in extra {
            object.insert(name.clone(), value.clone());
        }
    }
    json!({
        "event": "messages.upsert",
        "instance": "loja",
        "apikey": EVOLUTION_KEY,
        "data": {
            "key": {
                "id": id,
                "remoteJid": format!("{PHONE}@s.whatsapp.net"),
                "fromMe": true
            },
            "messageType": key,
            "message": {key: content},
            "messageTimestamp": 1795177000
        }
    })
}

fn media_message_event(id: &str, key: &str, mime: &str, extra: Value) -> Value {
    let mut content = json!({"mimetype": mime});
    if let Some(object) = content.as_object_mut()
        && let Some(extra) = extra.as_object()
    {
        for (name, value) in extra {
            object.insert(name.clone(), value.clone());
        }
    }
    json!({
        "event": "messages.upsert",
        "instance": "loja",
        "apikey": EVOLUTION_KEY,
        "data": {
            "key": {
                "id": id,
                "remoteJid": format!("{PHONE}@s.whatsapp.net"),
                "fromMe": false
            },
            "pushName": "Test Customer",
            "messageType": key,
            "message": {key: content},
            "messageTimestamp": 1795177000
        }
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn inbound_gif_playback_video_is_processed_as_a_first_frame_image() {
    let scenario = Scenario::new_inner("gif-playback", 1_048_576, None, true, None, None).await;
    let runtime = RuntimeText::of(PromptLocale::En);
    let mp4 = gif_playback_mp4();
    scenario.fake.respond(
        "MSG-GIF-PLAYBACK-1",
        201,
        json!({"base64": base64_of(&mp4), "mimetype": "video/mp4", "fileName": "gif.mp4"}),
    );
    let response = scenario
        .deliver(media_message_event(
            "MSG-GIF-PLAYBACK-1",
            "videoMessage",
            "video/mp4",
            json!({"gifPlayback": true, "fileName": "gif.mp4"}),
        ))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let message = response_message(&response);
    let ready = scenario.wait_ready(message).await;
    assert_eq!(ready.kind, "image");
    assert_eq!(ready.mime, "image/gif");
    let blob = fs::read(scenario.blobs.join(&ready.blob_path)).expect("reads stored gif");
    assert!(
        blob.starts_with(b"GIF89a") || blob.starts_with(b"GIF87a"),
        "stored blob is a GIF"
    );
    let expected = poph_files::vision_image::prepare(&blob).expect("prepares stored gif");
    let rendered = scenario.render_assistant_message(message);
    assert_eq!(
        rendered.images,
        vec![Part::Image {
            mime: expected.mime_type.to_owned(),
            bytes: expected.bytes,
        }]
    );
    assert!(rendered.text.contains(runtime.media_image_key));
    assert!(rendered.text.contains(GIF_FRAME_CONTEXT_EN));
    assert!(!rendered.text.contains(runtime.media_video_notice));
}

#[tokio::test(flavor = "multi_thread")]
async fn inbound_gif_image_carries_first_frame_context_for_the_assistant() {
    let scenario = Scenario::disk("gif-image", 1_048_576).await;
    let runtime = RuntimeText::of(PromptLocale::En);
    let gif = gif_first_frame();
    scenario.fake.respond(
        "MSG-GIF-IMAGE-1",
        201,
        json!({"base64": base64_of(&gif), "mimetype": "image/gif", "fileName": "animated.gif"}),
    );
    let response = scenario
        .deliver(media_message_event(
            "MSG-GIF-IMAGE-1",
            "imageMessage",
            "image/gif",
            json!({"fileName": "animated.gif"}),
        ))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let message = response_message(&response);
    let ready = scenario.wait_ready(message).await;
    assert_eq!(ready.kind, "image");
    assert_eq!(ready.mime, "image/gif");
    let blob = fs::read(scenario.blobs.join(&ready.blob_path)).expect("reads stored gif");
    assert_eq!(blob, gif);
    let rendered = scenario.render_assistant_message(message);
    assert_eq!(rendered.images.len(), 1);
    assert!(rendered.text.contains(runtime.media_image_key));
    assert!(rendered.text.contains(GIF_FRAME_CONTEXT_EN));
    assert!(!rendered.text.contains(runtime.media_video_notice));
}

#[tokio::test(flavor = "multi_thread")]
async fn inbound_gif_playback_falls_back_to_the_video_notice_when_the_frame_cannot_be_prepared() {
    let scenario = Scenario::disk("gif-fallback", 1_048_576).await;
    let runtime = RuntimeText::of(PromptLocale::En);
    let mp4 = gif_playback_mp4();
    scenario.fake.respond(
        "MSG-GIF-FALLBACK-1",
        201,
        json!({"base64": base64_of(&mp4), "mimetype": "video/mp4", "fileName": "gif.mp4"}),
    );
    let response = scenario
        .deliver(media_message_event(
            "MSG-GIF-FALLBACK-1",
            "videoMessage",
            "video/mp4",
            json!({"gifPlayback": true, "fileName": "gif.mp4"}),
        ))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let message = response_message(&response);
    let ready = scenario.wait_ready(message).await;
    assert_eq!(ready.kind, "video");
    assert_eq!(ready.mime, "video/mp4");
    let rendered = scenario.render_assistant_message(message);
    assert!(rendered.images.is_empty());
    assert!(rendered.text.contains(runtime.media_video_notice));
    assert!(!rendered.text.contains(GIF_FRAME_CONTEXT_EN));
}

#[tokio::test(flavor = "multi_thread")]
async fn inbound_image_and_pdf_are_stored_with_stored_at_and_captions() {
    let scenario = Scenario::disk("image-pdf", 4_096).await;
    scenario.fake.respond(
        "MSG-IMG-1",
        201,
        json!({"base64": PNG_BASE64, "mimetype": "image/png", "fileName": "photo.png"}),
    );
    let pdf = pdf_bytes();
    scenario.fake.respond(
        "MSG-PDF-1",
        201,
        json!({"base64": base64_of(&pdf), "mimetype": "application/pdf", "fileName": "document.pdf"}),
    );

    let image = scenario
        .deliver(image_event("MSG-IMG-1", "product photo"))
        .await;
    assert_eq!(image.status, StatusCode::OK, "{}", image.raw);
    let image_id = response_message(&image);
    let image_attachments = scenario.attachments(image_id);
    assert_eq!(image_attachments.len(), 1);
    assert_eq!(image_attachments[0].kind, "image");
    assert_eq!(image_attachments[0].extraction_status, "pending");
    assert_eq!(scenario.message_text(image_id), "product photo");
    let image_ready = scenario.wait_ready(image_id).await;
    assert_eq!(image_ready.mime, "image/png");
    assert_eq!(image_ready.extraction_status, "pending");
    assert!(image_ready.stored_at.is_some());
    assert_eq!(scenario.fake.download_calls(), 1);
    let image_blob = scenario.blobs.join(&image_ready.blob_path);
    assert!(image_blob.is_file());
    assert_eq!(fs::read(&image_blob).expect("image blob"), png_bytes());

    let document = scenario
        .deliver(document_event(
            "MSG-PDF-1",
            "application/pdf",
            "document.pdf",
            "invoice",
        ))
        .await;
    assert_eq!(document.status, StatusCode::OK, "{}", document.raw);
    let document_id = response_message(&document);
    let document_ready = scenario.wait_ready(document_id).await;
    assert_eq!(document_ready.mime, "application/pdf");
    assert_eq!(document_ready.size_bytes, pdf.len() as u64);
    assert!(
        matches!(
            document_ready.extraction_status.as_str(),
            "pending" | "failed" | "ok"
        ),
        "document extraction is pending or already processed: {}",
        document_ready.extraction_status
    );
    assert!(document_ready.stored_at.is_some());
    assert_eq!(scenario.fake.download_calls(), 2);
    assert_eq!(scenario.message_text(document_id), "invoice");
    let document_blob = scenario.blobs.join(&document_ready.blob_path);
    assert!(document_blob.is_file());
    assert_eq!(fs::read(&document_blob).expect("pdf blob"), pdf);
    assert_eq!(scenario.count("SELECT COUNT(*) FROM inbox"), 2);
    let events = scenario
        .store
        .org_events()
        .list_since(scenario.org, None, 100)
        .expect("lists org events");
    for message in [image_id, document_id] {
        assert!(
            events.iter().any(|event| {
                event.kind == "message.updated"
                    && serde_json::from_str::<Value>(&event.payload).ok()
                        == Some(json!({"message_id": message.to_string()}))
            }),
            "message.updated for {message}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn inbound_image_and_pdf_are_stored_in_s3_when_configured() {
    let Some(env) = load_s3_env() else {
        return;
    };
    let prefix = fresh_prefix("inbound");
    let scenario = Scenario::s3("s3-image-pdf", 4_096, &env, &prefix, false).await;
    scenario.fake.respond(
        "MSG-S3-IMG",
        201,
        json!({"base64": PNG_BASE64, "mimetype": "image/png", "fileName": "photo.png"}),
    );
    let pdf = pdf_bytes();
    scenario.fake.respond(
        "MSG-S3-PDF",
        201,
        json!({"base64": base64_of(&pdf), "mimetype": "application/pdf", "fileName": "document.pdf"}),
    );

    let image = scenario
        .deliver(image_event("MSG-S3-IMG", "photo in bucket"))
        .await;
    assert_eq!(image.status, StatusCode::OK, "{}", image.raw);
    let image_id = response_message(&image);
    let image_ready = scenario.wait_ready(image_id).await;
    assert!(image_ready.stored_at.is_some());
    let image_object = scenario
        .state
        .media()
        .get(scenario.org, &image_ready.sha256, 1_000_000)
        .await
        .expect("image object in the store");
    assert_eq!(image_object, png_bytes());

    let document = scenario
        .deliver(document_event(
            "MSG-S3-PDF",
            "application/pdf",
            "document.pdf",
            "pdf in bucket",
        ))
        .await;
    assert_eq!(document.status, StatusCode::OK, "{}", document.raw);
    let document_id = response_message(&document);
    let document_ready = scenario.wait_ready(document_id).await;
    assert!(document_ready.stored_at.is_some());
    let document_object = scenario
        .state
        .media()
        .get(scenario.org, &document_ready.sha256, 1_000_000)
        .await
        .expect("pdf object in the store");
    assert_eq!(document_object, pdf);
    cleanup_prefix(&env, &prefix).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn inbound_file_of_exactly_limit_is_stored() {
    let scenario = Scenario::disk("exact-inbound", 4_096).await;
    let mut pdf = pdf_bytes();
    pdf.resize(4_096, b'x');
    scenario.fake.respond(
        "MSG-EXACT-1",
        201,
        json!({"base64": base64_of(&pdf), "mimetype": "application/pdf", "fileName": "exact.pdf"}),
    );
    let response = scenario
        .deliver(document_event(
            "MSG-EXACT-1",
            "application/pdf",
            "exact.pdf",
            "exact size",
        ))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let message_id = response_message(&response);
    let ready = scenario.wait_ready(message_id).await;
    assert_eq!(ready.size_bytes, 4_096);
    assert!(ready.stored_at.is_some());
    assert_eq!(scenario.message_text(message_id), "exact size");
    let blob = scenario.blobs.join(&ready.blob_path);
    assert_eq!(fs::read(&blob).expect("exact blob"), pdf);
}

#[tokio::test(flavor = "multi_thread")]
async fn inbound_document_at_limit_is_stored_and_declared_oversize_fails() {
    let limit = 1_048_576u64;
    let scenario = Scenario::disk("limit-exact", limit).await;
    let pdf = exact_pdf(limit as usize);
    assert_eq!(pdf.len(), 1_048_576);
    scenario.fake.respond(
        "MSG-BIG-PDF-1",
        201,
        json!({"base64": base64_of(&pdf), "mimetype": "application/pdf", "fileName": "large.pdf"}),
    );
    let response = scenario
        .deliver(document_event(
            "MSG-BIG-PDF-1",
            "application/pdf",
            "large.pdf",
            "large valid pdf",
        ))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let message_id = response_message(&response);
    let ready = scenario.wait_ready(message_id).await;
    let calls_after_large = scenario.fake.download_calls();
    assert!(calls_after_large >= 1);
    assert_eq!(ready.mime, "application/pdf");
    assert_eq!(ready.size_bytes, limit);
    assert!(
        matches!(
            ready.extraction_status.as_str(),
            "pending" | "failed" | "ok"
        ),
        "document extraction is pending or already processed: {}",
        ready.extraction_status
    );
    assert!(ready.extracted_text.is_none());
    assert!(ready.stored_at.is_some());
    assert_eq!(scenario.message_text(message_id), "large valid pdf");
    let blob = scenario.blobs.join(&ready.blob_path);
    assert_eq!(fs::metadata(&blob).expect("blob metadata").len(), limit);
    assert_eq!(fs::read(&blob).expect("blob bytes"), pdf);
    assert!(
        scenario
            .state
            .media()
            .exists(scenario.org, &ready.sha256)
            .await
            .expect("media store lookup")
    );
    assert_eq!(scenario.count("SELECT COUNT(*) FROM messages"), 1);

    let mut oversize = image_event("MSG-OVER-1", "too big");
    oversize["data"]["message"]["imageMessage"]["fileLength"] = json!(limit + 1);
    let second = scenario.deliver(oversize).await;
    assert_eq!(second.status, StatusCode::OK, "{}", second.raw);
    let second_id = response_message(&second);
    let failed = scenario.wait_failed(second_id, "too_large").await;
    assert_eq!(failed.kind, "image");
    assert_eq!(scenario.fake.download_calls(), calls_after_large);
    assert_eq!(scenario.message_text(second_id), "too big");
    assert_eq!(scenario.count("SELECT COUNT(*) FROM messages"), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn declared_size_above_limit_marks_failed_too_large_without_download() {
    let scenario = Scenario::disk("declared", 4_096).await;
    let mut event = image_event("MSG-BIG-1", "big declared file");
    event["data"]["message"]["imageMessage"]["fileLength"] = json!(4_097u64);
    let response = scenario.deliver(event).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let message_id = response_message(&response);
    let failed = scenario.wait_failed(message_id, "too_large").await;
    assert_eq!(failed.kind, "image");
    assert_eq!(scenario.fake.download_calls(), 0);
    assert_eq!(scenario.message_text(message_id), "big declared file");
    assert_eq!(scenario.count("SELECT COUNT(*) FROM messages"), 1);
    assert_eq!(scenario.count("SELECT COUNT(*) FROM attachments"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn decoded_size_above_limit_marks_failed_too_large() {
    let scenario = Scenario::disk("decoded", 4_096).await;
    let oversized = vec![b'x'; 4_097];
    scenario.fake.respond(
        "MSG-HUGE-1",
        201,
        json!({"base64": base64_of(&oversized), "mimetype": "image/png"}),
    );
    let response = scenario
        .deliver(image_event("MSG-HUGE-1", "big decoded file"))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let message_id = response_message(&response);
    let failed = scenario.wait_failed(message_id, "too_large").await;
    assert_eq!(failed.kind, "image");
    assert_eq!(failed.size_bytes, 0);
    assert_eq!(scenario.fake.download_calls(), 1);
    assert_eq!(scenario.message_text(message_id), "big decoded file");
    assert_eq!(scenario.count("SELECT COUNT(*) FROM messages"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn expired_media_marks_failed_expired_and_keeps_caption() {
    let scenario = Scenario::disk("expired", 4_096).await;
    scenario.fake.respond(
        "MSG-EXP-1",
        404,
        json!({"status": 404, "error": "Not Found", "message": "Message not found"}),
    );
    let response = scenario
        .deliver(image_event("MSG-EXP-1", "gone already"))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let message_id = response_message(&response);
    let failed = scenario.wait_failed(message_id, "expired").await;
    assert_eq!(failed.kind, "image");
    assert_eq!(scenario.fake.download_calls(), 1);
    assert_eq!(scenario.message_text(message_id), "gone already");
    assert_eq!(scenario.count("SELECT COUNT(*) FROM messages"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn download_failure_schedules_retry_and_recovers() {
    let scenario = Scenario::disk("download-failure", 4_096).await;
    scenario
        .fake
        .respond("MSG-FAIL-1", 500, json!({"message": "internal failure"}));
    let response = scenario
        .deliver(image_event("MSG-FAIL-1", "could not download"))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let message_id = response_message(&response);
    scenario
        .wait_downloads(poph_evolution::client::MEDIA_DOWNLOAD_RETRIES as usize + 1)
        .await;
    let pending = scenario
        .wait_attachments(message_id, |items| {
            items.len() == 1 && items[0].download_attempts >= 1
        })
        .await;
    assert_eq!(pending[0].media_state, "pending");
    assert_eq!(pending[0].media_reason, None);
    let first_next = pending[0]
        .download_next_attempt_at
        .expect("first retry is scheduled");
    assert!(
        first_next - pending[0].created_at >= media_download::RETRY_BASE_MS,
        "first retry must be at least 60 s in the future, got {} ms",
        first_next - pending[0].created_at
    );
    assert!(
        first_next - pending[0].created_at < media_download::RETRY_BASE_MS + 30_000,
        "first retry must be about 60 s, got {} ms",
        first_next - pending[0].created_at
    );
    assert_eq!(scenario.message_text(message_id), "could not download");

    let before_second = scenario.store.now();
    scenario.force_retry_now(message_id);
    scenario.state.wake_media_download();
    let pending = scenario
        .wait_attachments(message_id, |items| {
            items.len() == 1 && items[0].download_attempts >= 2
        })
        .await;
    let second_next = pending[0]
        .download_next_attempt_at
        .expect("second retry is scheduled");
    assert!(
        second_next - before_second >= media_download::RETRY_BASE_MS * 2,
        "second retry must double to at least 120 s, got {} ms",
        second_next - before_second
    );
    assert!(
        second_next - before_second < media_download::RETRY_BASE_MS * 2 + 30_000,
        "second retry must be about 120 s, got {} ms",
        second_next - before_second
    );

    scenario.fake.respond(
        "MSG-FAIL-1",
        201,
        json!({"base64": PNG_BASE64, "mimetype": "image/png"}),
    );
    scenario.force_retry_now(message_id);
    scenario.state.wake_media_download();
    let ready = scenario.wait_ready(message_id).await;
    assert!(ready.stored_at.is_some());
    assert_eq!(scenario.message_text(message_id), "could not download");
    assert!(scenario.blobs.join(&ready.blob_path).is_file());
}

#[tokio::test(flavor = "multi_thread")]
async fn evolution_media_fetch_failure_is_retried_and_pdf_is_stored() {
    let scenario = Scenario::disk("media-fetch-retry", 4_096).await;
    let pdf = pdf_bytes();
    scenario.fake.respond_sequence(
        "MSG-RETRY-PDF",
        vec![
            evolution_media_failure("TypeError: fetch failed"),
            (
                201,
                json!({
                    "base64": base64_of(&pdf),
                    "mimetype": "application/pdf",
                    "fileName": "document.pdf",
                }),
            ),
        ],
    );
    let response = scenario
        .deliver(document_event(
            "MSG-RETRY-PDF",
            "application/pdf",
            "document.pdf",
            "retried invoice",
        ))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let message_id = response_message(&response);
    let ready = scenario.wait_ready(message_id).await;
    assert_eq!(
        scenario.fake.download_calls(),
        2,
        "one retry after the fetch failure"
    );
    assert_eq!(
        scenario.fake.download_ids(),
        vec!["MSG-RETRY-PDF".to_owned(), "MSG-RETRY-PDF".to_owned()],
        "the same message is requested in order"
    );
    assert_eq!(ready.mime, "application/pdf");
    assert_eq!(ready.size_bytes, pdf.len() as u64);
    assert!(ready.stored_at.is_some());
    assert_eq!(scenario.message_text(message_id), "retried invoice");
    let blob = scenario.blobs.join(&ready.blob_path);
    assert!(blob.is_file());
    assert_eq!(fs::read(&blob).expect("pdf blob"), pdf);
    assert!(
        scenario
            .state
            .media()
            .exists(scenario.org, &ready.sha256)
            .await
            .expect("media store lookup")
    );
    assert_eq!(scenario.count("SELECT COUNT(*) FROM messages"), 1);
    assert_eq!(scenario.count("SELECT COUNT(*) FROM inbox"), 1);
    let metrics = scenario.state.registry.render();
    assert!(
        metrics.contains("poph_calls_evolution_download_attachment_total 2"),
        "{metrics}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn evolution_media_fetch_failure_exhaustion_schedules_retry_then_fails_after_window() {
    let scenario = Scenario::disk("media-fetch-exhausted", 4_096).await;
    let (status, body) = evolution_media_failure("TypeError: fetch failed");
    scenario.fake.respond("MSG-EXHAUST-1", status, body);
    let response = scenario
        .deliver(image_event("MSG-EXHAUST-1", "could not fetch"))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let message_id = response_message(&response);
    scenario
        .wait_downloads(poph_evolution::client::MEDIA_DOWNLOAD_RETRIES as usize + 1)
        .await;
    let pending = scenario
        .wait_attachments(message_id, |items| {
            items.len() == 1 && items[0].download_attempts >= 1
        })
        .await;
    assert_eq!(pending[0].media_state, "pending");
    assert_eq!(pending[0].media_reason, None);
    let next = pending[0]
        .download_next_attempt_at
        .expect("retry is scheduled");
    assert!(
        next - pending[0].created_at >= media_download::RETRY_BASE_MS,
        "retry delay is milliseconds, got {} ms",
        next - pending[0].created_at
    );
    assert!(
        next - pending[0].created_at < media_download::RETRY_BASE_MS + 30_000,
        "retry delay is about 60 s, got {} ms",
        next - pending[0].created_at
    );
    assert_eq!(scenario.message_text(message_id), "could not fetch");
    let logs = log_text();
    assert!(
        logs.contains("outcome=\"response\""),
        "the media error category is logged: {logs}"
    );
    let metrics = scenario.state.registry.render();
    assert!(
        metrics.contains("poph_calls_evolution_download_attachment_total 3"),
        "{metrics}"
    );

    let connection =
        rusqlite::Connection::open(scenario.store.harness_path()).expect("opens database");
    connection
        .execute(
            "UPDATE attachments
                SET created_at = created_at - ?3, download_next_attempt_at = 0
              WHERE org_id = ?1 AND message_id = ?2",
            rusqlite::params![
                scenario.org.to_string(),
                message_id.to_string(),
                media_download::RETRY_WINDOW_MS,
            ],
        )
        .expect("ages the pending download by the 24 h window");
    drop(connection);
    scenario.state.wake_media_download();
    let failed = scenario.wait_failed(message_id, "download_failed").await;
    assert_eq!(failed.kind, "image");
    assert_eq!(scenario.message_text(message_id), "could not fetch");
    assert_eq!(scenario.count("SELECT COUNT(*) FROM messages"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn permanent_media_failures_are_not_retried_and_keep_message() {
    let scenario = Scenario::disk("media-permanent", 4_096).await;
    let (status, body) = evolution_media_failure("The message is not of the media type");
    scenario.fake.respond("MSG-PERM-400", status, body);
    scenario
        .fake
        .respond("MSG-PERM-INVALID", 201, json!({"unexpected": true}));
    scenario.fake.respond(
        "MSG-PERM-EXPIRED",
        400,
        json!({
            "status": 400,
            "error": "Bad Request",
            "response": {"message": ["Message not found"]},
        }),
    );

    let permanent = scenario
        .deliver(image_event("MSG-PERM-400", "not media"))
        .await;
    assert_eq!(permanent.status, StatusCode::OK, "{}", permanent.raw);
    let permanent_id = response_message(&permanent);
    let failed = scenario.wait_failed(permanent_id, "download_failed").await;
    assert_eq!(failed.download_attempts, 1);
    assert_eq!(scenario.fake.download_calls(), 1);
    assert_eq!(scenario.message_text(permanent_id), "not media");

    let invalid = scenario
        .deliver(image_event("MSG-PERM-INVALID", "invalid response"))
        .await;
    assert_eq!(invalid.status, StatusCode::OK, "{}", invalid.raw);
    let invalid_id = response_message(&invalid);
    let failed = scenario.wait_failed(invalid_id, "download_failed").await;
    assert_eq!(failed.download_attempts, 1);
    assert_eq!(scenario.fake.download_calls(), 2);
    assert_eq!(scenario.message_text(invalid_id), "invalid response");

    let expired = scenario
        .deliver(image_event("MSG-PERM-EXPIRED", "expired media"))
        .await;
    assert_eq!(expired.status, StatusCode::OK, "{}", expired.raw);
    let expired_id = response_message(&expired);
    let failed = scenario.wait_failed(expired_id, "expired").await;
    assert_eq!(failed.download_attempts, 1);
    assert_eq!(scenario.fake.download_calls(), 3);
    assert_eq!(scenario.message_text(expired_id), "expired media");
    assert_eq!(scenario.count("SELECT COUNT(*) FROM messages"), 3);
    assert_eq!(scenario.count("SELECT COUNT(*) FROM attachments"), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn zip_document_is_stored_and_ready() {
    let scenario = Scenario::disk("zip", 4_096).await;
    let zip_bytes = b"PK\x03\x04fake-zip-content".to_vec();
    scenario.fake.respond(
        "MSG-ZIP-1",
        201,
        json!({"base64": base64_of(&zip_bytes), "mimetype": "application/zip", "fileName": "package.zip"}),
    );
    let response = scenario
        .deliver(document_event(
            "MSG-ZIP-1",
            "application/zip",
            "package.zip",
            "the archive",
        ))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let message_id = response_message(&response);
    let ready = scenario.wait_ready(message_id).await;
    assert_eq!(scenario.fake.download_calls(), 1);
    assert_eq!(ready.kind, "document");
    assert_eq!(ready.mime, "application/zip");
    assert_eq!(ready.name, "package.zip");
    assert!(!ready.dangerous);
    assert_eq!(scenario.message_text(message_id), "the archive");
    assert_eq!(scenario.count("SELECT COUNT(*) FROM messages"), 1);
    assert_eq!(scenario.count("SELECT COUNT(*) FROM inbox"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn disguised_zip_document_is_stored_dangerous() {
    let scenario = Scenario::disk("zip-disguised", 4_096).await;
    let zip_bytes = b"PK\x03\x04fake-zip-content".to_vec();
    scenario.fake.respond(
        "MSG-ZIP-2",
        201,
        json!({"base64": base64_of(&zip_bytes), "mimetype": "application/pdf", "fileName": "package.pdf"}),
    );
    let response = scenario
        .deliver(document_event(
            "MSG-ZIP-2",
            "application/pdf",
            "package.pdf",
            "disguised archive",
        ))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let message_id = response_message(&response);
    let ready = scenario.wait_ready(message_id).await;
    assert_eq!(scenario.fake.download_calls(), 1);
    assert_eq!(ready.kind, "document");
    assert!(ready.dangerous);
    assert_ne!(ready.mime, "application/pdf");
    assert_eq!(scenario.message_text(message_id), "disguised archive");
    assert_eq!(scenario.count("SELECT COUNT(*) FROM messages"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn store_down_records_stored_at_null_and_reconciler_uploads_after_recovery() {
    let Some(env) = load_s3_env() else {
        return;
    };
    let prefix = fresh_prefix("down");
    let scenario = Scenario::s3("s3-down", 4_096, &env, &prefix, true).await;
    scenario.fake.respond(
        "MSG-DOWN-1",
        201,
        json!({"base64": PNG_BASE64, "mimetype": "image/png", "fileName": "photo.png"}),
    );
    let response = scenario
        .deliver(image_event("MSG-DOWN-1", "stored after recovery"))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let message_id = response_message(&response);
    let ready = scenario.wait_ready(message_id).await;
    assert_eq!(ready.stored_at, None);
    assert_eq!(scenario.message_text(message_id), "stored after recovery");
    let local_blob = scenario.blobs.join(&ready.blob_path);
    assert!(local_blob.is_file());
    assert_eq!(fs::read(&local_blob).expect("local blob"), png_bytes());
    assert_eq!(scenario.count("SELECT COUNT(*) FROM messages"), 1);
    let metrics = scenario.state.registry.render();
    assert!(
        metrics.contains("poph_media_uploads_total{source=\"whatsapp\",outcome=\"error\"} 1"),
        "{metrics}"
    );

    scenario
        .proxy
        .as_ref()
        .expect("proxy")
        .up
        .store(true, Ordering::SeqCst);
    let report: MediaSyncReport = media_sync::upload_pass(&scenario.state).await;
    assert_eq!(report.pending, 1, "{report:?}");
    assert_eq!(report.uploaded, 1, "{report:?}");
    assert_eq!(report.upload_failures, 0, "{report:?}");
    assert_eq!(report.store_errors, 0, "{report:?}");
    let attachments = scenario.attachments(message_id);
    assert!(attachments[0].stored_at.is_some());
    let direct = s3_client(&env);
    let key = format!(
        "{prefix}orgs/{}/attachments/{}",
        scenario.org, attachments[0].sha256
    );
    let object = direct
        .get_object(&key, 1_000_000)
        .await
        .expect("object uploaded by the reconciler");
    assert_eq!(object, png_bytes());
    let metrics = scenario.state.registry.render();
    assert!(
        metrics.contains("poph_media_uploads_total{source=\"reconciler\",outcome=\"ok\"} 1"),
        "{metrics}"
    );
    assert!(
        metrics.contains("poph_media_pending_uploads 0"),
        "{metrics}"
    );
    cleanup_prefix(&env, &prefix).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn minio_down_keeps_local_copy_and_reconciler_uploads_after_recovery() {
    let scenario = Scenario::fake_s3("minio-down", 4_096).await;
    let fake_s3 = scenario.fake_s3.clone().expect("fake S3");
    fake_s3.set_up(false);
    scenario.fake.respond(
        "MSG-MINIO-1",
        201,
        json!({"base64": PNG_BASE64, "mimetype": "image/png", "fileName": "photo.png"}),
    );
    let response = scenario
        .deliver(image_event("MSG-MINIO-1", "stored after recovery"))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let message_id = response_message(&response);
    let ready = scenario.wait_ready(message_id).await;
    assert_eq!(ready.stored_at, None);
    assert_eq!(ready.media_state, "ready");
    assert_eq!(ready.media_reason, None);
    assert_eq!(scenario.message_text(message_id), "stored after recovery");
    let local_blob = scenario.blobs.join(&ready.blob_path);
    assert!(local_blob.is_file());
    assert_eq!(fs::read(&local_blob).expect("local blob"), png_bytes());
    let metrics = scenario.state.registry.render();
    assert!(
        metrics.contains("poph_media_uploads_total{source=\"whatsapp\",outcome=\"error\"} 1"),
        "{metrics}"
    );

    fake_s3.set_up(true);
    let report: MediaSyncReport = media_sync::upload_pass(&scenario.state).await;
    assert_eq!(report.pending, 1, "{report:?}");
    assert_eq!(report.uploaded, 1, "{report:?}");
    assert_eq!(report.upload_failures, 0, "{report:?}");
    let stored = scenario.attachments(message_id);
    assert!(stored[0].stored_at.is_some());
    let expected_key = format!("orgs/{}/attachments/{}", scenario.org, stored[0].sha256);
    assert!(fake_s3.keys().contains(&expected_key));
    assert!(
        fake_s3
            .puts()
            .iter()
            .any(|(key, bytes)| key == &expected_key && bytes == &png_bytes())
    );
    let metrics = scenario.state.registry.render();
    assert!(
        metrics.contains("poph_media_uploads_total{source=\"reconciler\",outcome=\"ok\"} 1"),
        "{metrics}"
    );
    assert!(
        metrics.contains("poph_media_pending_uploads 0"),
        "{metrics}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn webhook_responds_within_one_second_while_evolution_holds_the_file() {
    let scenario = Scenario::disk("slow-webhook", 4_096).await;
    scenario.fake.respond(
        "MSG-SLOW-1",
        201,
        json!({"base64": PNG_BASE64, "mimetype": "image/png"}),
    );
    let (entered, release) = scenario.fake.hold_download("MSG-SLOW-1");
    let started = std::time::Instant::now();
    let response = scenario
        .deliver(image_event("MSG-SLOW-1", "slow media"))
        .await;
    let elapsed = started.elapsed();
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["situation"], "new", "{}", response.raw);
    assert!(
        elapsed < Duration::from_secs(1),
        "webhook answered in {elapsed:?}"
    );
    let message_id = response_message(&response);
    let attachments = scenario.attachments(message_id);
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0].media_state, "pending");
    entered.notified().await;
    release.notify_one();
    let ready = scenario.wait_ready(message_id).await;
    assert!(scenario.blobs.join(&ready.blob_path).is_file());
    assert_eq!(scenario.message_text(message_id), "slow media");
}

#[tokio::test(flavor = "multi_thread")]
async fn repeated_notice_creates_one_message_one_attachment_and_one_download() {
    let scenario = Scenario::disk("repeated-notice", 4_096).await;
    scenario.fake.respond(
        "MSG-REPEAT-1",
        201,
        json!({"base64": PNG_BASE64, "mimetype": "image/png"}),
    );
    let mut message_id = None;
    for _ in 0..10 {
        let response = scenario
            .deliver(image_event("MSG-REPEAT-1", "only once"))
            .await;
        assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
        if message_id.is_none() {
            assert_eq!(response.body["situation"], "new", "{}", response.raw);
            message_id = Some(response_message(&response));
        } else {
            assert_eq!(response.body["situation"], "duplicate", "{}", response.raw);
        }
    }
    let message_id = message_id.expect("first message id");
    let ready = scenario.wait_ready(message_id).await;
    assert!(ready.stored_at.is_some());
    assert_eq!(scenario.fake.download_calls(), 1);
    assert_eq!(scenario.count("SELECT COUNT(*) FROM messages"), 1);
    assert_eq!(scenario.count("SELECT COUNT(*) FROM attachments"), 1);
    assert_eq!(scenario.count("SELECT COUNT(*) FROM inbox"), 1);
    assert_eq!(scenario.message_text(message_id), "only once");
}

#[tokio::test(flavor = "multi_thread")]
async fn restart_during_download_finishes_storing_the_file() {
    let mut scenario = Scenario::disk("restart-mid-download", 4_096).await;
    scenario.fake.respond(
        "MSG-RESTART-1",
        201,
        json!({"base64": PNG_BASE64, "mimetype": "image/png"}),
    );
    let (entered, release) = scenario.fake.hold_download("MSG-RESTART-1");
    let response = scenario
        .deliver(image_event("MSG-RESTART-1", "restart me"))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let message_id = response_message(&response);
    entered.notified().await;
    let pending = scenario.attachments(message_id);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].media_state, "pending");
    assert_eq!(pending[0].lease_kind.as_deref(), Some("download"));

    scenario.stop_server().await;
    let stopped = scenario.attachments(message_id);
    assert_eq!(stopped[0].media_state, "pending");
    assert_eq!(
        stopped[0].lease_kind, None,
        "graceful shutdown releases only this worker's lease"
    );
    scenario.start_server().await;
    release.notify_one();
    let ready = scenario.wait_ready(message_id).await;
    assert_eq!(ready.media_state, "ready");
    assert!(ready.stored_at.is_some());
    let blob = scenario.blobs.join(&ready.blob_path);
    assert!(blob.is_file());
    assert_eq!(fs::read(&blob).expect("restarted blob"), png_bytes());
    assert_eq!(scenario.message_text(message_id), "restart me");
}

#[tokio::test(flavor = "multi_thread")]
async fn disk_low_defers_large_media_and_allows_small_media() {
    let scenario = Scenario::disk("disk-low", 100 * 1024 * 1024).await;
    scenario
        .state
        .set_available_disk_bytes(9 * 1024 * 1024 * 1024);
    scenario.fake.respond(
        "MSG-LARGE-WAIT",
        201,
        json!({"base64": PNG_BASE64, "mimetype": "image/png"}),
    );
    let mut large = image_event("MSG-LARGE-WAIT", "waits for space");
    large["data"]["message"]["imageMessage"]["fileLength"] = json!(25 * 1024 * 1024);
    let response = scenario.deliver(large).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let large_id = response_message(&response);
    let waiting = scenario
        .wait_attachments(large_id, |items| {
            items.len() == 1 && items[0].download_attempts >= 1
        })
        .await;
    assert_eq!(waiting[0].media_state, "pending");
    assert_eq!(waiting[0].media_reason, None);
    assert!(waiting[0].download_next_attempt_at.is_some());
    assert_eq!(scenario.fake.download_calls(), 0);
    assert_eq!(scenario.message_text(large_id), "waits for space");
    let logs = log_text();
    assert!(
        logs.contains("outcome=\"storage_low\""),
        "the disk space deferral is logged: {logs}"
    );

    scenario.fake.respond(
        "MSG-SMALL-OK",
        201,
        json!({"base64": PNG_BASE64, "mimetype": "image/png"}),
    );
    let mut small = image_event("MSG-SMALL-OK", "small fits");
    small["data"]["message"]["imageMessage"]["fileLength"] = json!(1_024u64);
    let small_response = scenario.deliver(small).await;
    assert_eq!(
        small_response.status,
        StatusCode::OK,
        "{}",
        small_response.raw
    );
    let small_id = response_message(&small_response);
    let small_ready = scenario.wait_ready(small_id).await;
    assert!(small_ready.stored_at.is_some());
    assert_eq!(scenario.fake.download_calls(), 1);

    scenario
        .state
        .set_available_disk_bytes(11 * 1024 * 1024 * 1024);
    scenario.force_retry_now(large_id);
    scenario.state.wake_media_download();
    let large_ready = scenario.wait_ready(large_id).await;
    assert!(large_ready.stored_at.is_some());
    assert!(scenario.blobs.join(&large_ready.blob_path).is_file());
    assert_eq!(scenario.fake.download_calls(), 2);
    assert_eq!(scenario.message_text(large_id), "waits for space");
}

#[tokio::test(flavor = "multi_thread")]
async fn all_media_kinds_become_ready_without_history_text() {
    let scenario = Scenario::disk("all-kinds", 1_048_576).await;
    let ogg = audio_bytes();
    scenario.fake.respond(
        "MSG-AUDIO-1",
        201,
        json!({"base64": base64_of(&ogg), "mimetype": "audio/ogg", "fileName": "voice.ogg"}),
    );
    scenario.fake.respond(
        "MSG-VIDEO-1",
        201,
        json!({"base64": base64_of(&video_bytes()), "mimetype": "video/mp4"}),
    );
    scenario.fake.respond(
        "MSG-PTV-1",
        201,
        json!({"base64": base64_of(&video_bytes()), "mimetype": "video/mp4"}),
    );
    scenario.fake.respond(
        "MSG-STICKER-1",
        201,
        json!({"base64": PNG_BASE64, "mimetype": "image/webp"}),
    );
    scenario.fake.respond(
        "MSG-DOC-1",
        201,
        json!({"base64": base64_of(b"plain notes"), "mimetype": "text/plain", "fileName": "notes.txt"}),
    );

    let audio = scenario
        .deliver(media_message_event(
            "MSG-AUDIO-1",
            "audioMessage",
            "audio/ogg",
            json!({"ptt": true, "seconds": 12}),
        ))
        .await;
    assert_eq!(audio.status, StatusCode::OK, "{}", audio.raw);
    let audio_id = response_message(&audio);
    let audio_ready = scenario.wait_ready(audio_id).await;
    assert_eq!(audio_ready.kind, "audio");
    assert!(audio_ready.voice);
    assert_eq!(audio_ready.duration_ms, Some(12_000));
    assert!(
        matches!(
            audio_ready.transcription_status.as_str(),
            "pending" | "disabled"
        ),
        "transcription is pending or disabled without a transcription section: {}",
        audio_ready.transcription_status
    );
    assert_eq!(scenario.message_text(audio_id), "");

    let video = scenario
        .deliver(media_message_event(
            "MSG-VIDEO-1",
            "videoMessage",
            "video/mp4",
            json!({"caption": "clip"}),
        ))
        .await;
    assert_eq!(video.status, StatusCode::OK, "{}", video.raw);
    let video_ready = scenario.wait_ready(response_message(&video)).await;
    assert_eq!(video_ready.kind, "video");
    assert_eq!(scenario.message_text(response_message(&video)), "clip");

    let ptv = scenario
        .deliver(media_message_event(
            "MSG-PTV-1",
            "ptvMessage",
            "video/mp4",
            json!({}),
        ))
        .await;
    assert_eq!(ptv.status, StatusCode::OK, "{}", ptv.raw);
    let ptv_ready = scenario.wait_ready(response_message(&ptv)).await;
    assert_eq!(ptv_ready.kind, "video");

    let sticker = scenario
        .deliver(media_message_event(
            "MSG-STICKER-1",
            "stickerMessage",
            "image/webp",
            json!({}),
        ))
        .await;
    assert_eq!(sticker.status, StatusCode::OK, "{}", sticker.raw);
    let sticker_ready = scenario.wait_ready(response_message(&sticker)).await;
    assert_eq!(sticker_ready.kind, "sticker");

    let document = scenario
        .deliver(media_message_event(
            "MSG-DOC-1",
            "documentMessage",
            "text/plain",
            json!({"fileName": "notes.txt"}),
        ))
        .await;
    assert_eq!(document.status, StatusCode::OK, "{}", document.raw);
    let document_ready = scenario.wait_ready(response_message(&document)).await;
    assert_eq!(document_ready.kind, "document");
    assert_eq!(document_ready.name, "notes.txt");

    for id in [
        audio_id,
        response_message(&video),
        response_message(&ptv),
        response_message(&sticker),
        response_message(&document),
    ] {
        let text = scenario.message_text(id);
        for phrase in [
            UnsupportedContent::Audio,
            UnsupportedContent::Video,
            UnsupportedContent::Sticker,
            UnsupportedContent::File,
            UnsupportedContent::FileTooLarge,
            UnsupportedContent::FileUnavailable,
        ] {
            assert!(
                !text.contains(phrase.history_text()),
                "unexpected fixed text in {text}"
            );
        }
    }
    assert_eq!(scenario.fake.download_calls(), 5);
}

#[tokio::test(flavor = "multi_thread")]
async fn contact_location_and_poll_remain_history_text() {
    let scenario = Scenario::disk("non-media", 4_096).await;
    let cases = [
        (
            "MSG-CONTACT-1",
            "contactMessage",
            UnsupportedContent::Contact,
        ),
        (
            "MSG-LOCATION-1",
            "locationMessage",
            UnsupportedContent::Location,
        ),
        (
            "MSG-POLL-1",
            "pollCreationMessage",
            UnsupportedContent::Poll,
        ),
    ];
    for (id, key, expected) in cases {
        let event = json!({
            "event": "messages.upsert",
            "instance": "loja",
            "apikey": EVOLUTION_KEY,
            "data": {
                "key": {
                    "id": id,
                    "remoteJid": format!("{PHONE}@s.whatsapp.net"),
                    "fromMe": false
                },
                "pushName": "Test Customer",
                "messageType": key,
                "message": {key: {"displayName": "Ana"}},
                "messageTimestamp": 1795177000
            }
        });
        let response = scenario.deliver(event).await;
        assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
        let message_id = response_message(&response);
        assert_eq!(scenario.message_text(message_id), expected.history_text());
        assert!(scenario.attachments(message_id).is_empty());
    }
    assert_eq!(scenario.fake.download_calls(), 0);
    assert_eq!(scenario.count("SELECT COUNT(*) FROM messages"), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn stored_event_messages_and_api_output_hide_whatsapp_media_fields() {
    let scenario = Scenario::disk("secrets", 4_096).await;
    scenario.fake.respond(
        "MSG-SECRET-1",
        201,
        json!({"base64": PNG_BASE64, "mimetype": "image/png"}),
    );
    let response = scenario
        .deliver(lid_image_event("MSG-SECRET-1", "private caption"))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let message_id = response_message(&response);
    let ready = scenario.wait_ready(message_id).await;
    assert!(ready.stored_at.is_some());
    let conversation = scenario.first_conversation();
    let (status, api_raw) = scenario.messages_api(conversation).await;
    assert_eq!(status, StatusCode::OK, "{}", api_raw);
    assert!(api_raw.contains("private caption"));
    let payloads: Vec<String> = {
        let connection =
            rusqlite::Connection::open(scenario.store.harness_path()).expect("database check");
        let mut statement = connection
            .prepare("SELECT payload_json FROM inbox")
            .expect("inbox query");
        statement
            .query_map([], |row| row.get::<_, String>(0))
            .expect("inbox rows")
            .map(|row| row.expect("payload"))
            .collect()
    };
    assert_eq!(payloads.len(), 1);
    let stored_text = scenario.message_text(message_id);
    let attachment_dump: String = {
        let connection =
            rusqlite::Connection::open(scenario.store.harness_path()).expect("database check");
        connection
            .query_row(
                "SELECT name || ' ' || mime || ' ' || sha256 || ' ' || blob_path || ' ' || COALESCE(extracted_text, '') FROM attachments",
                [],
                |row| row.get(0),
            )
            .expect("attachment row")
    };
    let logs = {
        tokio::time::sleep(Duration::from_millis(50)).await;
        log_text()
    };
    for forbidden in forbidden_values() {
        assert!(!response.raw.contains(forbidden), "response: {forbidden}");
        assert!(!api_raw.contains(forbidden), "api: {forbidden}");
        assert!(!payloads[0].contains(forbidden), "payload: {forbidden}");
        assert!(!stored_text.contains(forbidden), "message: {forbidden}");
        assert!(
            !attachment_dump.contains(forbidden),
            "attachment: {forbidden}"
        );
        assert!(!logs.contains(forbidden), "logs: {forbidden}");
    }
    assert!(!response.raw.contains(EVOLUTION_KEY));
    assert!(!logs.contains(EVOLUTION_KEY));
    assert!(!response.raw.contains(WEBHOOK_SECRET));
    assert!(!logs.contains(WEBHOOK_SECRET));
    assert_eq!(stored_text, "private caption");
    assert_eq!(scenario.attachments(message_id).len(), 1);
    assert!(scenario.attachments(message_id)[0].stored_at.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn retry_backlog_serves_due_row_before_future_rows() {
    let scenario = Scenario::disk("retry-backlog", 4_096).await;
    let old_message = scenario.seed_pending_attachments("MSG-BACKLOG-OLD", "old", 100);
    let future = scenario.store.now() + 3_600_000;
    let connection =
        rusqlite::Connection::open(scenario.store.harness_path()).expect("opens database");
    connection
        .execute(
            "UPDATE attachments SET download_next_attempt_at = ?3
              WHERE org_id = ?1 AND message_id = ?2",
            rusqlite::params![scenario.org.to_string(), old_message.to_string(), future,],
        )
        .expect("sets the future retry backlog");
    drop(connection);
    scenario.fake.respond(
        "MSG-BACKLOG-NEW",
        201,
        json!({"base64": PNG_BASE64, "mimetype": "image/png"}),
    );
    let response = scenario
        .deliver(image_event("MSG-BACKLOG-NEW", "new due media"))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let due_id = response_message(&response);
    let ready = scenario.wait_ready(due_id).await;
    assert!(ready.stored_at.is_some());
    assert_eq!(scenario.fake.download_calls(), 1);
    let connection =
        rusqlite::Connection::open(scenario.store.harness_path()).expect("opens database");
    let untouched: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM attachments
              WHERE org_id = ?1 AND message_id = ?2
                AND media_state = 'pending' AND download_attempts = 0",
            rusqlite::params![scenario.org.to_string(), old_message.to_string()],
            |row| row.get(0),
        )
        .expect("counts the future backlog");
    assert_eq!(untouched, 100);
}

#[tokio::test(flavor = "multi_thread")]
async fn unexpired_lease_survives_startup_and_resumes_at_expiry() {
    let mut scenario = Scenario::disk("foreign-lease", 4_096).await;
    let message_id = scenario.seed_pending_attachments("MSG-FOREIGN-LEASE", "foreign", 1);
    let until = scenario.store.now() + 4_000;
    let connection =
        rusqlite::Connection::open(scenario.store.harness_path()).expect("opens database");
    connection
        .execute(
            "UPDATE attachments
                SET lease_kind = 'download', lease_owner = 'previous-process', lease_until = ?3
              WHERE org_id = ?1 AND message_id = ?2",
            rusqlite::params![scenario.org.to_string(), message_id.to_string(), until,],
        )
        .expect("sets the foreign lease");
    drop(connection);
    scenario.fake.respond(
        "MSG-FOREIGN-LEASE",
        201,
        json!({"base64": PNG_BASE64, "mimetype": "image/png"}),
    );
    scenario.restart_server().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let waiting = scenario.attachments(message_id);
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].media_state, "pending");
    assert_eq!(waiting[0].lease_owner.as_deref(), Some("previous-process"));
    assert_eq!(waiting[0].lease_until, Some(until));
    assert_eq!(scenario.fake.download_calls(), 0);
    let ready = scenario.wait_ready(message_id).await;
    assert!(ready.stored_at.is_some());
    assert_eq!(scenario.fake.download_calls(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn lease_expiry_wake_resumes_without_new_traffic() {
    let scenario = Scenario::disk("lease-expiry-wake", 4_096).await;
    let message_id = scenario.seed_pending_attachments("MSG-LEASE-EXPIRY", "lease", 1);
    let until = scenario.store.now() + 4_000;
    let connection =
        rusqlite::Connection::open(scenario.store.harness_path()).expect("opens database");
    connection
        .execute(
            "UPDATE attachments
                SET lease_kind = 'download', lease_owner = 'crashed-worker', lease_until = ?3
              WHERE org_id = ?1 AND message_id = ?2",
            rusqlite::params![scenario.org.to_string(), message_id.to_string(), until,],
        )
        .expect("sets the crashed lease");
    drop(connection);
    scenario.fake.respond(
        "MSG-LEASE-EXPIRY",
        201,
        json!({"base64": PNG_BASE64, "mimetype": "image/png"}),
    );
    scenario.state.wake_media_download();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let waiting = scenario.attachments(message_id);
    assert_eq!(waiting[0].lease_owner.as_deref(), Some("crashed-worker"));
    assert_eq!(waiting[0].media_state, "pending");
    assert_eq!(scenario.fake.download_calls(), 0);
    let ready = scenario.wait_ready(message_id).await;
    assert!(ready.stored_at.is_some());
    assert_eq!(scenario.fake.download_calls(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn device_declared_size_is_used_for_limit_and_disk_checks() {
    let scenario = Scenario::disk("device-declared", 1_048_576).await;
    scenario
        .state
        .set_available_disk_bytes(9 * 1024 * 1024 * 1024);
    let response = scenario
        .deliver(device_media_event(
            "MSG-DEV-BIG",
            "imageMessage",
            "image/png",
            json!({"fileLength": 1_048_577u64, "caption": "big phone"}),
        ))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["effect"], "device", "{}", response.raw);
    let big_id = response_message(&response);
    let failed = scenario.wait_failed(big_id, "too_large").await;
    assert_eq!(failed.declared_size, Some(1_048_577));
    assert_eq!(failed.kind, "image");
    assert_eq!(scenario.fake.download_calls(), 0);
    assert_eq!(scenario.message_text(big_id), "big phone");

    scenario.fake.respond(
        "MSG-DEV-SMALL",
        201,
        json!({"base64": PNG_BASE64, "mimetype": "image/png"}),
    );
    let response = scenario
        .deliver(device_media_event(
            "MSG-DEV-SMALL",
            "imageMessage",
            "image/png",
            json!({"fileLength": 1_024u64, "caption": "small phone"}),
        ))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["effect"], "device", "{}", response.raw);
    let small_id = response_message(&response);
    let ready = scenario.wait_ready(small_id).await;
    assert_eq!(ready.declared_size, Some(1_024));
    assert_eq!(ready.kind, "image");
    assert_eq!(ready.name, "media.png");
    assert!(ready.stored_at.is_some());
    assert_eq!(scenario.fake.download_calls(), 1);
    assert_eq!(scenario.message_text(small_id), "small phone");
}

#[tokio::test(flavor = "multi_thread")]
async fn device_sticker_descriptor_survives_restart_mid_download() {
    let mut scenario = Scenario::disk("device-sticker", 4_096).await;
    scenario.fake.respond(
        "MSG-DEV-STICKER",
        201,
        json!({"base64": PNG_BASE64, "mimetype": "image/webp"}),
    );
    let (entered, release) = scenario.fake.hold_download("MSG-DEV-STICKER");
    let response = scenario
        .deliver(device_media_event(
            "MSG-DEV-STICKER",
            "stickerMessage",
            "image/webp",
            json!({"fileLength": 321u64, "contextInfo": {"isForwarded": true}}),
        ))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["effect"], "device", "{}", response.raw);
    let message_id = response_message(&response);
    entered.notified().await;
    let pending = scenario.attachments(message_id);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].kind, "sticker");
    assert!(pending[0].forwarded);
    assert_eq!(pending[0].declared_size, Some(321));
    assert_eq!(pending[0].media_state, "pending");
    scenario.stop_server().await;
    scenario.start_server().await;
    release.notify_one();
    let ready = scenario.wait_ready(message_id).await;
    assert_eq!(ready.kind, "sticker");
    assert!(ready.forwarded);
    assert_eq!(ready.declared_size, Some(321));
    assert_eq!(ready.name, "media.webp");
    assert_eq!(
        scenario.fake.download_calls(),
        2,
        "one aborted attempt and one resumed attempt"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn device_voice_descriptor_survives_restart_mid_download() {
    let mut scenario = Scenario::disk("device-voice", 1_048_576).await;
    scenario.fake.respond(
        "MSG-DEV-VOICE",
        201,
        json!({"base64": base64_of(&audio_bytes()), "mimetype": "audio/ogg"}),
    );
    let (entered, release) = scenario.fake.hold_download("MSG-DEV-VOICE");
    let response = scenario
        .deliver(device_media_event(
            "MSG-DEV-VOICE",
            "audioMessage",
            "audio/ogg",
            json!({
                "ptt": true,
                "seconds": 7,
                "fileLength": 999u64,
                "contextInfo": {"isForwarded": true}
            }),
        ))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["effect"], "device", "{}", response.raw);
    let message_id = response_message(&response);
    entered.notified().await;
    let pending = scenario.attachments(message_id);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].kind, "audio");
    assert!(pending[0].voice);
    assert!(pending[0].forwarded);
    assert_eq!(pending[0].duration_ms, Some(7_000));
    assert_eq!(pending[0].declared_size, Some(999));
    assert_eq!(pending[0].media_state, "pending");
    scenario.stop_server().await;
    scenario.start_server().await;
    release.notify_one();
    let ready = scenario.wait_ready(message_id).await;
    assert_eq!(ready.kind, "audio");
    assert!(ready.voice);
    assert!(ready.forwarded);
    assert_eq!(ready.duration_ms, Some(7_000));
    assert_eq!(ready.declared_size, Some(999));
    assert_eq!(ready.name, "media.ogg");
    assert!(
        matches!(ready.transcription_status.as_str(), "pending" | "disabled"),
        "transcription is pending or disabled without a transcription section: {}",
        ready.transcription_status
    );
    assert_eq!(
        scenario.fake.download_calls(),
        2,
        "one aborted attempt and one resumed attempt"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sixty_second_download_hold_with_concurrent_wakes_finishes_once() {
    let scenario = Scenario::disk("hold-60", 4_096).await;
    scenario.fake.respond(
        "MSG-HOLD-60",
        201,
        json!({"base64": PNG_BASE64, "mimetype": "image/png"}),
    );
    let (entered, release) = scenario.fake.hold_download("MSG-HOLD-60");
    let response = scenario
        .deliver(image_event("MSG-HOLD-60", "held for a minute"))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    let message_id = response_message(&response);
    entered.notified().await;
    let wake_state = scenario.state.clone();
    let waker = tokio::spawn(async move {
        for _ in 0..240 {
            wake_state.wake_media_download();
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    });
    tokio::time::sleep(Duration::from_secs(60)).await;
    let pending = scenario.attachments(message_id);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].media_state, "pending");
    assert_eq!(pending[0].lease_kind.as_deref(), Some("download"));
    assert_eq!(scenario.fake.download_calls(), 1);
    release.notify_one();
    let ready = scenario.wait_ready(message_id).await;
    waker.abort();
    assert!(ready.stored_at.is_some());
    assert_eq!(scenario.fake.download_calls(), 1);
    assert_eq!(scenario.message_text(message_id), "held for a minute");
}

const CLOCK_T0: i64 = 1_800_000_000_000;

#[tokio::test(flavor = "multi_thread")]
async fn seven_large_downloads_use_the_single_slot_without_spending_waiting_leases() {
    let scenario = Scenario::disk_with_clock("large-slot-queue", 100 * 1024 * 1024, CLOCK_T0).await;
    let mut message_ids = Vec::new();
    let large_size = 25 * 1024 * 1024u64;
    for index in 0..7 {
        scenario.set_clock(CLOCK_T0 + (index as i64) * 1_000);
        let external_id = format!("MSG-LARGE-{index}");
        scenario.fake.respond(
            &external_id,
            201,
            json!({"base64": PNG_BASE64, "mimetype": "image/png"}),
        );
        message_ids.push(scenario.seed_pending_media(
            &external_id,
            &format!("large-{index}.bin"),
            "application/octet-stream",
            PendingMediaMetadata {
                kind: "document".to_owned(),
                voice: false,
                forwarded: false,
                duration_ms: None,
                declared_size: Some(large_size),
            },
        ));
    }
    scenario.set_clock(CLOCK_T0 + 60_000);
    let mut gate = Some(scenario.fake.hold_download("MSG-LARGE-0"));
    scenario.state.wake_media_download();
    for index in 0..7 {
        let (entered, release) = gate.take().expect("gate for the admitted large file");
        tokio::time::timeout(Duration::from_secs(5), entered.notified())
            .await
            .expect("large transfer admitted");
        let admitted_at = scenario.store.now();
        let current = scenario.attachments(message_ids[index])[0].clone();
        assert_eq!(current.media_state, "pending");
        assert_eq!(current.lease_kind.as_deref(), Some("download"));
        assert_eq!(
            current.lease_until,
            Some(admitted_at + media_download::DOWNLOAD_LEASE_MS)
        );
        for waiting in &message_ids[index + 1..] {
            let record = scenario.attachments(*waiting)[0].clone();
            assert_eq!(
                record.lease_kind, None,
                "large files waiting for the slot must not hold a lease"
            );
            assert_eq!(record.media_state, "pending");
        }
        scenario.set_clock(admitted_at + 20 * 60 * 1000);
        if index + 1 < 7 {
            gate = Some(
                scenario
                    .fake
                    .hold_download(&format!("MSG-LARGE-{}", index + 1)),
            );
        }
        release.notify_one();
        let ready = scenario.wait_ready(message_ids[index]).await;
        assert_eq!(ready.declared_size, Some(large_size));
        assert!(ready.stored_at.is_some());
    }
    assert_eq!(scenario.fake.download_calls(), 7);
}

#[tokio::test(flavor = "multi_thread")]
async fn rejected_completion_advances_attempts_and_window_ends_pending() {
    let scenario = Scenario::disk_with_clock("rejected-completion", 1_048_576, CLOCK_T0).await;
    let message_id = scenario.seed_pending_media(
        "MSG-REJECT-1",
        "photo.png",
        "image/png",
        PendingMediaMetadata {
            kind: "image".to_owned(),
            voice: false,
            forwarded: false,
            duration_ms: None,
            declared_size: Some(1_024),
        },
    );
    scenario.fake.respond(
        "MSG-REJECT-1",
        201,
        json!({"base64": PNG_BASE64, "mimetype": "image/png"}),
    );
    let (entered, release) = scenario.fake.hold_download("MSG-REJECT-1");
    scenario.state.wake_media_download();
    tokio::time::timeout(Duration::from_secs(5), entered.notified())
        .await
        .expect("download admitted");
    let expired_at = CLOCK_T0 + media_download::DOWNLOAD_LEASE_MS + 1_000;
    scenario.set_clock(expired_at);
    release.notify_one();
    let retried = scenario
        .wait_attachments(message_id, |items| {
            items.len() == 1 && items[0].download_attempts == 1 && items[0].lease_kind.is_none()
        })
        .await;
    assert_eq!(retried[0].media_state, "pending");
    assert_eq!(
        retried[0].download_next_attempt_at,
        Some(expired_at + media_download::RETRY_BASE_MS)
    );
    assert!(retried[0].stored_at.is_none());
    assert_eq!(scenario.fake.download_calls(), 1);

    scenario.force_retry_now(message_id);
    let (entered, release) = scenario.fake.hold_download("MSG-REJECT-1");
    scenario.state.wake_media_download();
    tokio::time::timeout(Duration::from_secs(5), entered.notified())
        .await
        .expect("second download admitted");
    scenario.set_clock(CLOCK_T0 + media_download::RETRY_WINDOW_MS + 1_000);
    release.notify_one();
    let failed = scenario.wait_failed(message_id, "download_failed").await;
    assert_eq!(failed.download_attempts, 2);
    assert_eq!(failed.download_next_attempt_at, None);
    assert_eq!(failed.lease_kind, None);
    assert!(failed.stored_at.is_none());
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        scenario.fake.download_calls(),
        2,
        "a terminal failure must not re-enqueue the attachment"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn rejected_completion_at_attempt_ceiling_fails_terminal() {
    let scenario = Scenario::disk_with_clock("rejected-ceiling", 1_048_576, CLOCK_T0).await;
    let message_id = scenario.seed_pending_media(
        "MSG-CEILING-1",
        "photo.png",
        "image/png",
        PendingMediaMetadata {
            kind: "image".to_owned(),
            voice: false,
            forwarded: false,
            duration_ms: None,
            declared_size: Some(1_024),
        },
    );
    let ceiling_attempts = media_download::MAX_DOWNLOAD_ATTEMPTS - 1;
    let connection =
        rusqlite::Connection::open(scenario.store.harness_path()).expect("opens database");
    connection
        .execute(
            "UPDATE attachments SET download_attempts = ?3
              WHERE org_id = ?1 AND message_id = ?2",
            rusqlite::params![
                scenario.org.to_string(),
                message_id.to_string(),
                ceiling_attempts,
            ],
        )
        .expect("sets the attempt ceiling");
    drop(connection);
    scenario.fake.respond(
        "MSG-CEILING-1",
        201,
        json!({"base64": PNG_BASE64, "mimetype": "image/png"}),
    );
    let (entered, release) = scenario.fake.hold_download("MSG-CEILING-1");
    scenario.state.wake_media_download();
    tokio::time::timeout(Duration::from_secs(5), entered.notified())
        .await
        .expect("download admitted");
    scenario.set_clock(CLOCK_T0 + media_download::DOWNLOAD_LEASE_MS + 1_000);
    release.notify_one();
    let failed = scenario.wait_failed(message_id, "download_failed").await;
    assert_eq!(failed.download_attempts, ceiling_attempts + 1);
    assert_eq!(failed.download_next_attempt_at, None);
    assert_eq!(failed.lease_kind, None);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(scenario.fake.download_calls(), 1);
}

struct Outbound {
    folder: PathBuf,
    blobs: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    conversation: ConversationId,
    fake: FakeEvolution,
    output: WhatsAppOutput,
    evo_task: Option<tokio::task::JoinHandle<()>>,
}

impl Outbound {
    async fn new(label: &str, limit: u64) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "poph-media-outbound-{label}-{}-{}",
            std::process::id(),
            now_nanos()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("dados")).expect("data folder");
        let fake = FakeEvolution::new();
        let (url_evo, evo_task) = start_fake_evolution(fake.clone()).await;

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("dados");
        config.server.port = 7481;
        config.media.max_file_bytes = limit;
        config.validate().expect("valid configuration");
        let blobs = config.blobs();
        let store = Arc::new(Store::open(&config).expect("opens database"));
        let org = store
            .orgs()
            .create(NewOrg {
                name: "Outbound Org".to_owned(),
                slug: "outbound-org".to_owned(),
                config_json: String::new(),
            })
            .expect("creates org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Outbound Agent".to_owned(),
                    slug: "outbound-agent".to_owned(),
                    ..Default::default()
                },
            )
            .expect("creates agent")
            .id;
        let integration: IntegrationId = store
            .create_integration(org, agent, "whatsapp".to_owned(), "active".to_owned())
            .expect("creates integration")
            .id
            .parse()
            .expect("integration id");
        let conversation = store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: Some(integration),
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(PHONE.to_owned()),
                    target_department: None,
                },
            )
            .expect("creates conversation")
            .id;
        config.evolution = Some(EvolutionConfig {
            url_base: url_evo,
            webhook_base_url: None,
            instances: vec![EvolutionInstanceConfig {
                org_id: org.to_string(),
                instance: "loja".to_owned(),
                integration_id: integration.to_string(),
                secret_env: "POPH_MEDIA_TEST_WEBHOOK_SECRET".to_owned(),
            }],
            ..Default::default()
        });
        config
            .validate()
            .expect("valid configuration with evolution");
        let channels = poph_server::evolution::channels_from_config(
            &config,
            Some(Secret::new(EVOLUTION_KEY.to_owned())),
            &|name| (name == "POPH_MEDIA_TEST_WEBHOOK_SECRET").then(|| WEBHOOK_SECRET.to_owned()),
        )
        .expect("channels from configuration");
        assert_eq!(channels[0].attachment_limit, limit);
        let options = WhatsAppOutputOptions {
            backoff: Backoff {
                base: Duration::from_millis(1),
                factor: 2,
                cap: Duration::from_millis(5),
            },
            ..WhatsAppOutputOptions::default()
        };
        let output = WhatsAppOutput::new(Arc::clone(&store), channels, blobs.clone(), options);
        Self {
            folder,
            blobs,
            store,
            org,
            conversation,
            fake,
            output,
            evo_task: Some(evo_task),
        }
    }

    fn enqueue_file(&self, seq: u32, content: &[u8], size_bytes: u64) -> OutboxItem {
        let sha = "b".repeat(64);
        let relative = format!("{}/{}", self.org, sha);
        let path = self.blobs.join(&relative);
        fs::create_dir_all(path.parent().expect("blob folder")).expect("blob folder");
        fs::write(&path, content).expect("writes blob");
        self.store
            .outbox()
            .enqueue(
                self.org,
                NewOutboxItem {
                    conversation_id: self.conversation,
                    turn_id: TurnId::generate(),
                    seq,
                    kind: "file".to_owned(),
                    content_json: json!({
                        "blob_ref": relative,
                        "file_id": "01a1f6a5-cd9b-7000-8000-000000000000",
                        "name": "exact.pdf",
                        "mime": "application/pdf",
                        "size_bytes": size_bytes,
                        "sha256": sha,
                    })
                    .to_string(),
                },
            )
            .expect("enqueues outbox")
            .1
    }

    fn state_of(&self, item: &OutboxItem) -> OutboxItem {
        self.store
            .outbox()
            .get(self.org, item.id)
            .expect("reads outbox item")
    }
}

impl Drop for Outbound {
    fn drop(&mut self) {
        if let Some(task) = self.evo_task.take() {
            task.abort();
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[tokio::test]
async fn outbound_exactly_limit_is_sent_with_equal_bytes() {
    let limit = 4_096usize;
    let scenario = Outbound::new("exact", limit as u64).await;
    let content = vec![b'z'; limit];
    let item = scenario.enqueue_file(0, &content, limit as u64);
    let report = scenario.output.cycle().await.expect("cycle");
    assert_eq!(report.sent, 1, "{report:?}");
    assert_eq!(report.permanent_failures, 0, "{report:?}");
    assert_eq!(scenario.state_of(&item).state, OutboxState::Sent);
    let sent = scenario.fake.sent();
    assert_eq!(sent.len(), 1);
    let body = &sent[0];
    assert_eq!(body["number"], PHONE);
    assert_eq!(body["mediatype"], "document");
    assert_eq!(body["mimetype"], "application/pdf");
    assert_eq!(body["fileName"], "exact.pdf");
    let encoded = body["media"].as_str().expect("base64 media");
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .expect("decodes");
    assert_eq!(decoded, content);
}

#[tokio::test]
async fn outbound_above_limit_fails_as_definitive_outbox_error() {
    let limit = 4_096u64;
    let scenario = Outbound::new("above", limit).await;
    let item = scenario.enqueue_file(0, b"x", limit + 1);
    let report = scenario.output.cycle().await.expect("cycle");
    assert_eq!(report.sent, 0, "{report:?}");
    assert_eq!(report.permanent_failures, 1, "{report:?}");
    let state = scenario.state_of(&item);
    assert_eq!(state.state, OutboxState::Failed);
    assert!(state.last_error.is_some());
    assert!(
        scenario.fake.sent().is_empty(),
        "the fake sendMedia must not be called"
    );
    let blob = scenario
        .blobs
        .join(format!("{}/{}", scenario.org, "b".repeat(64)));
    assert!(blob.is_file(), "the stored blob is kept after the refusal");
}

struct Core {
    folder: PathBuf,
    blobs: PathBuf,
    store: Store,
    media: MediaStore,
    metrics: poph_types::metrics::MediaMetrics,
    registry: Registry,
    fake_s3: FakeS3,
    s3_task: Option<tokio::task::JoinHandle<()>>,
    clock: Arc<AtomicI64>,
}

impl Core {
    async fn new(label: &str) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "poph-media-core-{label}-{}-{}",
            std::process::id(),
            now_nanos()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("dados")).expect("data folder");
        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("dados");
        config.server.port = 7482;
        config.validate().expect("valid configuration");
        let blobs = config.blobs();
        let clock = Arc::new(AtomicI64::new(1_000));
        let clock_handle = Arc::clone(&clock);
        let store = Store::open(&config)
            .expect("opens database")
            .with_clock(Arc::new(move || clock_handle.load(Ordering::SeqCst)));
        let registry = Registry::new();
        let metrics =
            poph_types::metrics::MediaMetrics::register(&registry).expect("media metrics");
        let (url, fake_s3, s3_task) = start_fake_s3("test-bucket").await;
        let s3_config = MediaS3Config {
            endpoint: url,
            region: "us-east-1".to_owned(),
            bucket: "test-bucket".to_owned(),
            prefix: "prefix/".to_owned(),
            path_style: true,
            access_key_env: "UNUSED_ACCESS".to_owned(),
            secret_key_env: "UNUSED_SECRET".to_owned(),
        };
        let media = MediaStore::s3(
            &s3_config,
            "test-access",
            Secret::new("test-secret".to_owned()),
            Some(metrics.clone()),
        )
        .expect("media store");
        Self {
            folder,
            blobs,
            store,
            media,
            metrics,
            registry,
            fake_s3,
            s3_task: Some(s3_task),
            clock,
        }
    }

    fn create_org(&self, slug: &str) -> OrgId {
        self.store
            .orgs()
            .create(NewOrg {
                name: format!("Org {slug}"),
                slug: slug.to_owned(),
                config_json: String::new(),
            })
            .expect("creates org")
            .id
    }

    fn pending_file(
        &self,
        org: OrgId,
        sha_seed: u8,
        content: &[u8],
        at: i64,
    ) -> (MessageId, String, Vec<u8>) {
        self.clock.store(at, Ordering::SeqCst);
        let sha = format!("{sha_seed:02x}").repeat(32);
        let blob_path = format!("{org}/{sha}");
        let path = self.blobs.join(&blob_path);
        fs::create_dir_all(path.parent().expect("blob folder")).expect("blob folder");
        fs::write(&path, content).expect("writes blob");
        let participants = vec!["user:ana".to_owned()];
        let conversation = self
            .store
            .internal_chat()
            .create(
                org,
                NewInternalConversation {
                    title: Some("Shift"),
                    created_by: "user:ana",
                    participant_ids: &participants,
                },
            )
            .expect("creates internal conversation");
        let message = self
            .store
            .internal_chat()
            .post_file(
                org,
                conversation.id,
                "user:ana",
                "Ana",
                "caption",
                NewAttachmentFile {
                    name: "file.pdf",
                    mime: "application/pdf",
                    size_bytes: content.len() as u64,
                    sha256: &sha,
                    blob_path: &blob_path,
                    extracted_text: None,
                    extraction_status: "failed",
                },
                None,
            )
            .expect("posts pending file");
        (message.id, sha, content.to_vec())
    }

    fn stored_at(&self, org: OrgId, message: MessageId) -> Option<i64> {
        self.store
            .messages()
            .attachments(org, message)
            .expect("attachments")
            .first()
            .and_then(|attachment| attachment.stored_at)
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        if let Some(task) = self.s3_task.take() {
            task.abort();
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[tokio::test]
async fn reconciler_uploads_pending_oldest_first_and_marks_stored() {
    let core = Core::new("upload").await;
    let org = core.create_org("upload");
    let (old_message, old_sha, old_bytes) = core.pending_file(org, 0x0a, b"first-bytes", 1_000);
    let (new_message, new_sha, new_bytes) = core.pending_file(org, 0x0b, b"second-bytes", 2_000);
    assert_eq!(
        core.store
            .messages()
            .pending_attachment_uploads(10)
            .expect("pending")
            .len(),
        2
    );
    let report = mock_pending_report(&core, 5_000).await;
    assert_eq!(
        report,
        MediaSyncReport {
            pending: 2,
            uploaded: 2,
            upload_failures: 0,
            deleted: 0,
            invalid_keys: 0,
            store_errors: 0,
        }
    );
    let puts = core.fake_s3.puts();
    assert_eq!(puts.len(), 2);
    assert_eq!(
        puts[0].0,
        format!("prefix/orgs/{org}/attachments/{old_sha}")
    );
    assert_eq!(puts[0].1, old_bytes);
    assert_eq!(
        puts[1].0,
        format!("prefix/orgs/{org}/attachments/{new_sha}")
    );
    assert_eq!(puts[1].1, new_bytes);
    assert_eq!(core.stored_at(org, old_message), Some(5_000));
    assert_eq!(core.stored_at(org, new_message), Some(5_000));
    assert!(
        core.store
            .messages()
            .pending_attachment_uploads(10)
            .expect("pending")
            .is_empty()
    );
    let metrics = core.registry.render();
    assert!(
        metrics.contains("poph_media_uploads_total{source=\"reconciler\",outcome=\"ok\"} 2"),
        "{metrics}"
    );
    assert!(
        metrics.contains("poph_media_store_ops_total{op=\"put\",outcome=\"ok\"} 2"),
        "{metrics}"
    );
    assert!(
        metrics.contains("poph_media_pending_uploads 0"),
        "{metrics}"
    );
}

async fn mock_pending_report(core: &Core, now: i64) -> MediaSyncReport {
    media_sync::sync_pending(&core.store, &core.media, &core.metrics, &core.blobs, now).await
}

#[tokio::test]
async fn reconciler_stops_on_store_error_and_recovers() {
    let core = Core::new("store-error").await;
    let org = core.create_org("store-error");
    let (first_message, _, _) = core.pending_file(org, 0x1a, b"first", 1_000);
    let (second_message, _, _) = core.pending_file(org, 0x1b, b"second", 2_000);
    core.fake_s3.fail_next_put();
    let failed = mock_pending_report(&core, 5_000).await;
    assert_eq!(failed.pending, 2, "{failed:?}");
    assert_eq!(failed.uploaded, 0, "{failed:?}");
    assert_eq!(failed.upload_failures, 1, "{failed:?}");
    assert_eq!(failed.store_errors, 1, "{failed:?}");
    assert!(core.fake_s3.puts().is_empty());
    assert_eq!(core.stored_at(org, first_message), None);
    assert_eq!(core.stored_at(org, second_message), None);
    assert_eq!(
        core.store
            .messages()
            .pending_attachment_uploads(10)
            .expect("pending")
            .len(),
        2
    );
    let metrics = core.registry.render();
    assert!(
        metrics.contains("poph_media_uploads_total{source=\"reconciler\",outcome=\"error\"} 1"),
        "{metrics}"
    );
    assert!(
        metrics.contains("poph_media_store_ops_total{op=\"put\",outcome=\"error\"} 1"),
        "{metrics}"
    );
    let recovered = mock_pending_report(&core, 6_000).await;
    assert_eq!(recovered.pending, 2, "{recovered:?}");
    assert_eq!(recovered.uploaded, 2, "{recovered:?}");
    assert_eq!(recovered.upload_failures, 0, "{recovered:?}");
    assert_eq!(recovered.store_errors, 0, "{recovered:?}");
    assert_eq!(core.fake_s3.puts().len(), 2);
    assert_eq!(core.stored_at(org, first_message), Some(6_000));
    assert_eq!(core.stored_at(org, second_message), Some(6_000));
    let metrics = core.registry.render();
    assert!(
        metrics.contains("poph_media_uploads_total{source=\"reconciler\",outcome=\"ok\"} 2"),
        "{metrics}"
    );
    assert!(
        metrics.contains("poph_media_pending_uploads 0"),
        "{metrics}"
    );
}

#[tokio::test]
async fn reconciler_processes_at_most_the_batch_of_fifty() {
    let core = Core::new("batch").await;
    let org = core.create_org("batch");
    for index in 0..(PENDING_BATCH + 2) {
        let seed = (index % 200) as u8 + 1;
        core.pending_file(
            org,
            seed,
            format!("file-{index}").as_bytes(),
            1_000 + index as i64,
        );
    }
    let report = mock_pending_report(&core, 9_000).await;
    assert_eq!(report.pending, PENDING_BATCH + 2, "{report:?}");
    assert_eq!(report.uploaded, PENDING_BATCH, "{report:?}");
    assert_eq!(
        core.store
            .messages()
            .pending_attachment_uploads(10)
            .expect("pending")
            .len(),
        2
    );
    let metrics = core.registry.render();
    assert!(
        metrics.contains("poph_media_pending_uploads 2"),
        "{metrics}"
    );
    let second = mock_pending_report(&core, 9_500).await;
    assert_eq!(second.uploaded, 2, "{second:?}");
    assert_eq!(second.pending, 2, "{second:?}");
    assert!(
        core.store
            .messages()
            .pending_attachment_uploads(10)
            .expect("pending")
            .is_empty()
    );
}

#[tokio::test]
async fn orphan_sweep_deletes_old_unreferenced_and_keeps_new_referenced_and_other_org() {
    let core = Core::new("sweep").await;
    let org = core.create_org("sweep");
    let (referenced_message, referenced_sha, _) =
        core.pending_file(org, 0xc1, b"keep-referenced", 100);
    core.store
        .messages()
        .mark_attachment_stored(
            org,
            {
                let attachments = core
                    .store
                    .messages()
                    .attachments(org, referenced_message)
                    .expect("attachments");
                attachments[0].id
            },
            100,
        )
        .expect("mark stored");
    let old_sha = "d1".repeat(32);
    let new_sha = "d2".repeat(32);
    let other_org = OrgId::generate();
    let other_sha = "d3".repeat(32);
    let old_key = format!("prefix/orgs/{org}/attachments/{old_sha}");
    let new_key = format!("prefix/orgs/{org}/attachments/{new_sha}");
    let referenced_key = format!("prefix/orgs/{org}/attachments/{referenced_sha}");
    let other_key = format!("prefix/orgs/{other_org}/attachments/{other_sha}");
    let invalid_key = format!("prefix/orgs/{org}/attachments/0000-not-a-content-hash");
    core.fake_s3
        .insert(&old_key, b"old", "2026-12-14T10:00:00.000Z");
    core.fake_s3
        .insert(&new_key, b"new", "2026-12-14T11:30:00.000Z");
    core.fake_s3
        .insert(&referenced_key, b"referenced", "2026-12-14T09:00:00.000Z");
    core.fake_s3
        .insert(&other_key, b"other", "2026-12-14T09:00:00.000Z");
    core.fake_s3
        .insert(&invalid_key, b"garbage", "2026-12-14T09:00:00.000Z");
    let now = media_sync::parse_iso8601_seconds("2026-12-14T12:00:00Z").expect("now");
    let report = media_sync::sweep_orphans(&core.store, &core.media, &core.metrics, now).await;
    assert_eq!(
        report,
        MediaSyncReport {
            pending: 0,
            uploaded: 0,
            upload_failures: 0,
            deleted: 1,
            invalid_keys: 1,
            store_errors: 0,
        }
    );
    assert_eq!(core.fake_s3.deletes(), vec![old_key.clone()]);
    assert_eq!(
        core.fake_s3.prefixes(),
        vec![format!("prefix/orgs/{org}/attachments/")]
    );
    let keys = core.fake_s3.keys();
    assert!(!keys.contains(&old_key));
    assert!(keys.contains(&new_key));
    assert!(keys.contains(&referenced_key));
    assert!(keys.contains(&other_key));
    assert!(keys.contains(&invalid_key));
    let metrics = core.registry.render();
    assert!(
        metrics.contains("poph_media_store_ops_total{op=\"delete\",outcome=\"ok\"} 1"),
        "{metrics}"
    );
    assert!(
        metrics.contains("poph_media_store_ops_total{op=\"list\",outcome=\"ok\"} 1"),
        "{metrics}"
    );
}

#[tokio::test]
async fn orphan_sweep_stops_when_the_store_is_unavailable() {
    let core = Core::new("sweep-down").await;
    let org = core.create_org("sweep-down");
    let old_sha = "e1".repeat(32);
    let old_key = format!("prefix/orgs/{org}/attachments/{old_sha}");
    core.fake_s3
        .insert(&old_key, b"old", "2026-12-14T10:00:00.000Z");
    core.fake_s3.set_up(false);
    let now = media_sync::parse_iso8601_seconds("2026-12-14T12:00:00Z").expect("now");
    let report = media_sync::sweep_orphans(&core.store, &core.media, &core.metrics, now).await;
    assert_eq!(report.deleted, 0);
    assert_eq!(report.store_errors, 1);
    assert!(core.fake_s3.deletes().is_empty());
    assert!(core.fake_s3.keys().contains(&old_key));
}

#[test]
fn media_constants_and_limits_match_the_contract() {
    assert_eq!(ATTACHMENT_CAP, 104_857_600);
    assert_eq!(MEDIA_DOWNLOAD_TIMEOUT, Duration::from_secs(600));
    assert_eq!(
        poph_evolution::client::MEDIA_DOWNLOAD_BUDGET,
        Duration::from_secs(960)
    );
    let limit = HarnessConfig::default().media.max_file_bytes;
    assert_eq!(limit, 104_857_600);
    assert!(media_sync::SYNC_INTERVAL >= Duration::from_secs(300));
    assert!(media_sync::SWEEP_INTERVAL >= Duration::from_secs(3600));
    assert_eq!(media_download::DOWNLOAD_LEASE_MS, 1_800_000);
    assert_eq!(media_download::RETRY_BASE_MS, 60_000);
    assert_eq!(media_download::RETRY_CAP_MS, 21_600_000);
    assert_eq!(media_download::RETRY_WINDOW_MS, 86_400_000);
    assert_eq!(media_download::MAX_DOWNLOAD_ATTEMPTS, 12);
}
