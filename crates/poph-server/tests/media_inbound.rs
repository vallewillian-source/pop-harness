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
use poph_evolution::client::MEDIA_DOWNLOAD_TIMEOUT;
use poph_evolution::{ATTACHMENT_CAP, ConfigEvolution, EvolutionClient, SECRET_HEADER};
use poph_files::FileConfig;
use poph_media::{MediaStore, S3Client};
use poph_server::ServerState;
use poph_server::evolution::EvolutionChannel;
use poph_server::media_sync::{self, MediaSyncReport, PENDING_BATCH};
use poph_server::whatsapp_output::{WhatsAppOutput, WhatsAppOutputOptions};
use poph_store::{
    NewAgent, NewAttachmentFile, NewConversation, NewInternalConversation, NewOrg, NewOutboxItem,
    OutboxItem, OutboxState, Page, Store,
};
use poph_types::config::{
    EvolutionConfig, EvolutionInstanceConfig, GlobalTokenConfig, MediaBackend, MediaS3Config,
};
use poph_types::{
    ConversationId, HarnessConfig, IntegrationId, MessageId, OrgId, Registry, Secret, TurnId,
    UnsupportedContent,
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

fn png_bytes() -> Vec<u8> {
    base64::engine::general_purpose::STANDARD
        .decode(PNG_BASE64)
        .expect("PNG fixture")
}

fn pdf_bytes() -> Vec<u8> {
    b"%PDF-1.4\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>\n%%EOF\n".to_vec()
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

#[derive(Clone)]
struct FakeEvolution {
    responses: Arc<Mutex<HashMap<String, FakeResponse>>>,
    sequences: Arc<Mutex<HashMap<String, DownloadSequence>>>,
    download_ids: Arc<Mutex<Vec<String>>>,
    downloads: Arc<AtomicUsize>,
    sent_media: Arc<Mutex<Vec<Value>>>,
}

impl FakeEvolution {
    fn new() -> Self {
        Self {
            responses: Arc::new(Mutex::new(HashMap::new())),
            sequences: Arc::new(Mutex::new(HashMap::new())),
            download_ids: Arc::new(Mutex::new(Vec::new())),
            downloads: Arc::new(AtomicUsize::new(0)),
            sent_media: Arc::new(Mutex::new(Vec::new())),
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
    store: Arc<Store>,
    state: ServerState,
    org: OrgId,
    fake: FakeEvolution,
    disable: Option<oneshot::Sender<()>>,
    evo_task: Option<tokio::task::JoinHandle<()>>,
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
        Self::new_inner(label, limit, None, false).await
    }

    async fn disk_real_extractor(label: &str, limit: u64) -> Self {
        Self::new_inner(label, limit, None, true).await
    }

    async fn s3(label: &str, limit: u64, env: &S3TestEnv, prefix: &str, via_proxy: bool) -> Self {
        let (endpoint, proxy) = if via_proxy {
            let proxy = start_toggle_proxy(&env.endpoint).await;
            (format!("http://127.0.0.1:{}", proxy.port), Some(proxy))
        } else {
            (env.endpoint.clone(), None)
        };
        let setup = Some((env, prefix, endpoint));
        let mut scenario = Self::new_inner(label, limit, setup, false).await;
        scenario.proxy = proxy;
        scenario
    }

    async fn new_inner(
        label: &str,
        limit: u64,
        s3_setup: Option<(&S3TestEnv, &str, String)>,
        real_extractor: bool,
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

        let store = Arc::new(Store::open(&config).expect("opens the database"));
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

        let state = ServerState::new(Arc::clone(&store), config)
            .expect("server state")
            .with_evolution_channels(channels)
            .with_files(files);
        let server_state = state.clone();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = listener.local_addr().expect("local address");
        let (disable, signal) = oneshot::channel();
        tokio::spawn(async move {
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
            store,
            state,
            org,
            fake,
            disable: Some(disable),
            evo_task: Some(evo_task),
            proxy: None,
        };
        scenario.wait_until_up().await;
        scenario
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
        if let Some(task) = self.evo_task.take() {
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
    assert_eq!(scenario.fake.download_calls(), 1);
    let image_id = response_message(&image);
    let image_attachments = scenario.attachments(image_id);
    assert_eq!(image_attachments.len(), 1);
    assert_eq!(image_attachments[0].mime, "image/png");
    assert_eq!(image_attachments[0].extraction_status, "skipped");
    assert!(image_attachments[0].stored_at.is_some());
    assert_eq!(scenario.message_text(image_id), "product photo");
    let image_blob = scenario.blobs.join(&image_attachments[0].blob_path);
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
    assert_eq!(scenario.fake.download_calls(), 2);
    let document_id = response_message(&document);
    let document_attachments = scenario.attachments(document_id);
    assert_eq!(document_attachments.len(), 1);
    assert_eq!(document_attachments[0].mime, "application/pdf");
    assert_eq!(document_attachments[0].size_bytes, pdf.len() as u64);
    assert!(document_attachments[0].stored_at.is_some());
    assert_eq!(scenario.message_text(document_id), "invoice");
    let document_blob = scenario.blobs.join(&document_attachments[0].blob_path);
    assert!(document_blob.is_file());
    assert_eq!(fs::read(&document_blob).expect("pdf blob"), pdf);
    assert_eq!(scenario.count("SELECT COUNT(*) FROM inbox"), 2);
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
    let image_attachments = scenario.attachments(image_id);
    assert_eq!(image_attachments.len(), 1);
    assert!(image_attachments[0].stored_at.is_some());
    let image_object = scenario
        .state
        .media()
        .get(scenario.org, &image_attachments[0].sha256, 1_000_000)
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
    let document_attachments = scenario.attachments(document_id);
    assert_eq!(document_attachments.len(), 1);
    assert!(document_attachments[0].stored_at.is_some());
    let document_object = scenario
        .state
        .media()
        .get(scenario.org, &document_attachments[0].sha256, 1_000_000)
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
    let attachments = scenario.attachments(message_id);
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0].size_bytes, 4_096);
    assert!(attachments[0].stored_at.is_some());
    assert_eq!(scenario.message_text(message_id), "exact size");
    let blob = scenario.blobs.join(&attachments[0].blob_path);
    assert_eq!(fs::read(&blob).expect("exact blob"), pdf);
}

#[tokio::test(flavor = "multi_thread")]
async fn inbound_document_at_default_limit_uses_real_extractor_and_is_stored() {
    let limit = 20_971_520u64;
    assert!(real_extractor_path().is_file());
    let scenario = Scenario::disk_real_extractor("real-extractor-default", limit).await;
    let pdf = exact_pdf(limit as usize);
    assert_eq!(pdf.len(), 20_971_520);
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
    assert_eq!(scenario.fake.download_calls(), 1);
    let message_id = response_message(&response);
    let attachments = scenario.attachments(message_id);
    assert_eq!(
        attachments.len(),
        1,
        "the accepted document is stored, not FileUnavailable"
    );
    assert_eq!(attachments[0].mime, "application/pdf");
    assert_eq!(attachments[0].size_bytes, limit);
    assert_eq!(attachments[0].extraction_status, "failed");
    assert!(attachments[0].extracted_text.is_none());
    assert!(attachments[0].stored_at.is_some());
    assert_eq!(scenario.message_text(message_id), "large valid pdf");
    let blob = scenario.blobs.join(&attachments[0].blob_path);
    assert_eq!(fs::metadata(&blob).expect("blob metadata").len(), limit);
    assert_eq!(fs::read(&blob).expect("blob bytes"), pdf);
    assert!(
        scenario
            .state
            .media()
            .exists(scenario.org, &attachments[0].sha256)
            .await
            .expect("media store lookup")
    );
    assert_eq!(scenario.count("SELECT COUNT(*) FROM messages"), 1);

    let mut oversize = image_event("MSG-OVER-1", "too big");
    oversize["data"]["message"]["imageMessage"]["fileLength"] = json!(limit + 1);
    let second = scenario.deliver(oversize).await;
    assert_eq!(second.status, StatusCode::OK, "{}", second.raw);
    assert_eq!(
        scenario.fake.download_calls(),
        1,
        "above the configured limit it is not downloaded"
    );
    let second_id = response_message(&second);
    assert_eq!(
        scenario.message_text(second_id),
        format!(
            "too big\n{}",
            UnsupportedContent::FileTooLarge.history_text()
        )
    );
    assert!(scenario.attachments(second_id).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn declared_size_above_limit_skips_download_and_records_history() {
    let scenario = Scenario::disk("declared", 4_096).await;
    let mut event = image_event("MSG-BIG-1", "big declared file");
    event["data"]["message"]["imageMessage"]["fileLength"] = json!(4_097u64);
    let response = scenario.deliver(event).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(scenario.fake.download_calls(), 0);
    let message_id = response_message(&response);
    assert_eq!(
        scenario.message_text(message_id),
        format!(
            "big declared file\n{}",
            UnsupportedContent::FileTooLarge.history_text()
        )
    );
    assert!(scenario.attachments(message_id).is_empty());
    assert_eq!(scenario.count("SELECT COUNT(*) FROM messages"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn decoded_size_above_limit_records_history() {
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
    assert_eq!(scenario.fake.download_calls(), 1);
    let message_id = response_message(&response);
    assert_eq!(
        scenario.message_text(message_id),
        format!(
            "big decoded file\n{}",
            UnsupportedContent::FileTooLarge.history_text()
        )
    );
    assert!(scenario.attachments(message_id).is_empty());
    assert_eq!(scenario.count("SELECT COUNT(*) FROM messages"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn expired_media_records_file_unavailable() {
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
    assert_eq!(scenario.fake.download_calls(), 1);
    let message_id = response_message(&response);
    assert_eq!(
        scenario.message_text(message_id),
        format!(
            "gone already\n{}",
            UnsupportedContent::FileUnavailable.history_text()
        )
    );
    assert!(scenario.attachments(message_id).is_empty());
    assert_eq!(scenario.count("SELECT COUNT(*) FROM messages"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn download_failure_records_file_unavailable() {
    let scenario = Scenario::disk("download-failure", 4_096).await;
    scenario
        .fake
        .respond("MSG-FAIL-1", 500, json!({"message": "internal failure"}));
    let response = scenario
        .deliver(image_event("MSG-FAIL-1", "could not download"))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(
        scenario.fake.download_calls(),
        3,
        "the bounded retries on 500 are exhausted"
    );
    let message_id = response_message(&response);
    assert_eq!(
        scenario.message_text(message_id),
        format!(
            "could not download\n{}",
            UnsupportedContent::FileUnavailable.history_text()
        )
    );
    assert!(scenario.attachments(message_id).is_empty());
    assert_eq!(scenario.count("SELECT COUNT(*) FROM messages"), 1);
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
    let message_id = response_message(&response);
    let attachments = scenario.attachments(message_id);
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0].mime, "application/pdf");
    assert_eq!(attachments[0].size_bytes, pdf.len() as u64);
    assert!(attachments[0].stored_at.is_some());
    assert_eq!(scenario.message_text(message_id), "retried invoice");
    let blob = scenario.blobs.join(&attachments[0].blob_path);
    assert!(blob.is_file());
    assert_eq!(fs::read(&blob).expect("pdf blob"), pdf);
    assert!(
        scenario
            .state
            .media()
            .exists(scenario.org, &attachments[0].sha256)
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
async fn evolution_media_fetch_failure_exhaustion_records_history_without_attachment() {
    let scenario = Scenario::disk("media-fetch-exhausted", 4_096).await;
    let (status, body) = evolution_media_failure("TypeError: fetch failed");
    scenario.fake.respond("MSG-EXHAUST-1", status, body);
    let response = scenario
        .deliver(image_event("MSG-EXHAUST-1", "could not fetch"))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(
        scenario.fake.download_calls(),
        poph_evolution::client::MEDIA_DOWNLOAD_RETRIES as usize + 1,
        "the retries are bounded"
    );
    let message_id = response_message(&response);
    assert_eq!(
        scenario.message_text(message_id),
        format!(
            "could not fetch\n{}",
            UnsupportedContent::FileUnavailable.history_text()
        )
    );
    assert!(scenario.attachments(message_id).is_empty());
    assert_eq!(scenario.count("SELECT COUNT(*) FROM messages"), 1);
    let logs = log_text();
    assert!(
        logs.contains("outcome=\"response\""),
        "the media error category is logged: {logs}"
    );
    assert!(
        logs.contains("WhatsApp media not downloaded; the message continues with a history text"),
        "{logs}"
    );
    let metrics = scenario.state.registry.render();
    assert!(
        metrics.contains("poph_calls_evolution_download_attachment_total 3"),
        "{metrics}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn permanent_media_failures_are_not_retried_and_keep_history() {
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
    assert_eq!(scenario.fake.download_calls(), 1);
    let permanent_id = response_message(&permanent);
    assert_eq!(
        scenario.message_text(permanent_id),
        format!(
            "not media\n{}",
            UnsupportedContent::FileUnavailable.history_text()
        )
    );
    assert!(scenario.attachments(permanent_id).is_empty());

    let invalid = scenario
        .deliver(image_event("MSG-PERM-INVALID", "invalid response"))
        .await;
    assert_eq!(invalid.status, StatusCode::OK, "{}", invalid.raw);
    assert_eq!(scenario.fake.download_calls(), 2);
    let invalid_id = response_message(&invalid);
    assert_eq!(
        scenario.message_text(invalid_id),
        format!(
            "invalid response\n{}",
            UnsupportedContent::FileUnavailable.history_text()
        )
    );
    assert!(scenario.attachments(invalid_id).is_empty());

    let expired = scenario
        .deliver(image_event("MSG-PERM-EXPIRED", "expired media"))
        .await;
    assert_eq!(expired.status, StatusCode::OK, "{}", expired.raw);
    assert_eq!(scenario.fake.download_calls(), 3);
    let expired_id = response_message(&expired);
    assert_eq!(
        scenario.message_text(expired_id),
        format!(
            "expired media\n{}",
            UnsupportedContent::FileUnavailable.history_text()
        )
    );
    assert!(scenario.attachments(expired_id).is_empty());
    assert_eq!(scenario.count("SELECT COUNT(*) FROM messages"), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn zip_document_records_file_and_message_exists() {
    let scenario = Scenario::disk("zip", 4_096).await;
    let response = scenario
        .deliver(document_event(
            "MSG-ZIP-1",
            "application/zip",
            "package.zip",
            "the archive",
        ))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(scenario.fake.download_calls(), 0);
    let message_id = response_message(&response);
    assert_eq!(
        scenario.message_text(message_id),
        format!("the archive\n{}", UnsupportedContent::File.history_text())
    );
    assert!(scenario.attachments(message_id).is_empty());
    assert_eq!(scenario.count("SELECT COUNT(*) FROM messages"), 1);
    assert_eq!(scenario.count("SELECT COUNT(*) FROM inbox"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn disguised_zip_document_records_file_history() {
    let scenario = Scenario::disk("zip-disguised", 4_096).await;
    let zip_bytes = b"PK\x03\x04fake-zip-content";
    scenario.fake.respond(
        "MSG-ZIP-2",
        201,
        json!({"base64": base64_of(zip_bytes), "mimetype": "application/pdf", "fileName": "package.pdf"}),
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
    assert_eq!(scenario.fake.download_calls(), 1);
    let message_id = response_message(&response);
    assert_eq!(
        scenario.message_text(message_id),
        format!(
            "disguised archive\n{}",
            UnsupportedContent::File.history_text()
        )
    );
    assert!(scenario.attachments(message_id).is_empty());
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
    let attachments = scenario.attachments(message_id);
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0].stored_at, None);
    assert_eq!(scenario.message_text(message_id), "stored after recovery");
    let local_blob = scenario.blobs.join(&attachments[0].blob_path);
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
    assert_eq!(scenario.message_text(message_id), "private caption");
    assert_eq!(scenario.attachments(message_id).len(), 1);
    assert!(scenario.attachments(message_id)[0].stored_at.is_some());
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
}
