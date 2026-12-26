use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use futures::stream;
use poph_types::{OutboundReply, truncate_caption};
use reqwest::header::{CONTENT_LENGTH, HeaderValue};
use reqwest::{Body, Method};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::client::{
    DEFAULT_BODY_CAP, EvolutionClient, MEDIA_DOWNLOAD_RETRIES, Operation, attachment_body_cap,
    is_expired_attachment, is_transient_download_error, normalized_mime, normalized_name,
    provider_message, retry_delay, sent_message_id,
};
use crate::error::{EvolutionError, TransferError};
use crate::webhook::{AttachmentToDownload, declared_size};

pub const TEXT_TIMEOUT: Duration = Duration::from_secs(20);

pub const ATTACHMENT_TIMEOUT_BASE_SECS: u64 = 120;
pub const ATTACHMENT_TIMEOUT_CAP_SECS: u64 = 600;
pub const ATTACHMENT_TIMEOUT_STEP_BYTES: u64 = 200 * 1024;
pub const ATTACHMENT_TIMEOUT_CAP: Duration = Duration::from_secs(ATTACHMENT_TIMEOUT_CAP_SECS);

pub const LARGE_TRANSFER_BYTES: u64 = 20 * 1024 * 1024;
pub const MAX_SMALL_TRANSFERS_PER_SERVER: usize = 4;
pub const MAX_LARGE_TRANSFERS_PER_SERVER: usize = 1;

const BASE64_FLUSH_BYTES: usize = 64 * 1024;
const META_LIMIT: usize = 16 * 1024;
const MAX_JSON_DEPTH: usize = 64;
const UPLOAD_CHUNK_BYTES: usize = 64 * 1024;

pub fn attachment_timeout(size_bytes: u64) -> Duration {
    let steps = if size_bytes == 0 {
        0
    } else {
        size_bytes.div_ceil(ATTACHMENT_TIMEOUT_STEP_BYTES)
    };
    let seconds = ATTACHMENT_TIMEOUT_BASE_SECS
        .saturating_add(steps)
        .min(ATTACHMENT_TIMEOUT_CAP_SECS);
    Duration::from_secs(seconds)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboundMediaType {
    Image,
    Audio,
    Document,
}

impl OutboundMediaType {
    pub fn as_str(self) -> &'static str {
        match self {
            OutboundMediaType::Image => "image",
            OutboundMediaType::Audio => "audio",
            OutboundMediaType::Document => "document",
        }
    }
}

pub fn outbound_media_type(mime: &str, name: &str) -> OutboundMediaType {
    let base = mime
        .trim()
        .to_ascii_lowercase()
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_owned();
    if base.starts_with("image/") {
        return OutboundMediaType::Image;
    }
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let playable_mime = matches!(
        base.as_str(),
        "audio/mpeg"
            | "audio/mp3"
            | "audio/mpeg3"
            | "audio/x-mpeg"
            | "audio/mp4"
            | "audio/m4a"
            | "audio/x-m4a"
            | "audio/aac"
            | "audio/x-aac"
            | "audio/amr"
            | "audio/amr-wb"
            | "audio/ogg"
            | "audio/opus"
            | "application/ogg"
    );
    let generic_mime =
        base.is_empty() || base == "application/octet-stream" || base == "binary/octet-stream";
    let playable_extension = matches!(
        extension.as_str(),
        "mp3" | "m4a" | "aac" | "amr" | "ogg" | "opus" | "oga"
    );
    let document_extension = matches!(extension.as_str(), "wav" | "flac" | "aiff" | "aif" | "aifc");
    if document_extension || (base.starts_with("audio/") && !playable_mime) {
        return OutboundMediaType::Document;
    }
    if playable_extension && (playable_mime || generic_mime) {
        return OutboundMediaType::Audio;
    }
    if playable_mime {
        return OutboundMediaType::Audio;
    }
    OutboundMediaType::Document
}

struct ServerLimits {
    small: Arc<Semaphore>,
    large: Arc<Semaphore>,
}

static SERVER_LIMITS: OnceLock<Mutex<HashMap<String, Arc<ServerLimits>>>> = OnceLock::new();

fn server_key(url_base: &str) -> String {
    reqwest::Url::parse(url_base)
        .map(|url| url.origin().ascii_serialization())
        .unwrap_or_else(|_| url_base.trim().trim_end_matches('/').to_owned())
}

fn limits_for(url_base: &str) -> Arc<ServerLimits> {
    let registry = SERVER_LIMITS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = registry.lock().unwrap_or_else(|error| error.into_inner());
    guard
        .entry(server_key(url_base))
        .or_insert_with(|| {
            Arc::new(ServerLimits {
                small: Arc::new(Semaphore::new(MAX_SMALL_TRANSFERS_PER_SERVER)),
                large: Arc::new(Semaphore::new(MAX_LARGE_TRANSFERS_PER_SERVER)),
            })
        })
        .clone()
}

pub struct TransferPermit {
    limits: Arc<ServerLimits>,
    small: Option<OwnedSemaphorePermit>,
    large: Option<OwnedSemaphorePermit>,
}

impl TransferPermit {
    pub async fn acquire(url_base: &str, size_bytes: Option<u64>) -> Self {
        let limits = limits_for(url_base);
        if size_bytes.is_some_and(|size| size > LARGE_TRANSFER_BYTES) {
            let large = limits.large.clone().acquire_owned().await.ok();
            return Self {
                limits,
                small: None,
                large,
            };
        }
        let small = limits.small.clone().acquire_owned().await.ok();
        Self {
            limits,
            small,
            large: None,
        }
    }

    pub fn is_large(&self) -> bool {
        self.large.is_some()
    }

    pub async fn promote_large(&mut self) {
        if self.large.is_some() {
            return;
        }
        let large = self.limits.large.clone().acquire_owned().await.ok();
        self.large = large;
        self.small = None;
    }
}

#[derive(Debug)]
pub struct DownloadedMediaFile {
    path: Option<PathBuf>,
    pub mime: String,
    pub name: Option<String>,
    pub size_bytes: u64,
    pub message_id: String,
}

impl DownloadedMediaFile {
    pub fn path(&self) -> &Path {
        self.path.as_deref().unwrap_or_else(|| Path::new(""))
    }

    pub fn into_path(mut self) -> PathBuf {
        self.path.take().unwrap_or_default()
    }
}

impl Drop for DownloadedMediaFile {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn create_temp_file(dir: &Path) -> Result<(PathBuf, tokio::fs::File), TransferError> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    for _ in 0..16 {
        let sequence = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!(
            "poph-evolution-{}-{nanos}-{sequence}.tmp",
            std::process::id()
        ));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).read(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&path) {
            Ok(file) => return Ok((path, tokio::fs::File::from_std(file))),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(TransferError::Io {
                    operation: "create temporary media file".to_owned(),
                    reason: error.to_string(),
                });
            }
        }
    }
    Err(TransferError::Io {
        operation: "create temporary media file".to_owned(),
        reason: "could not find an unused file name".to_owned(),
    })
}

fn declared_size_in_data(data: &Value) -> Option<u64> {
    let mut message = data.get("message")?.clone();
    for _ in 0..8 {
        let next = message
            .get("ephemeralMessage")
            .or_else(|| message.get("viewOnceMessage"))
            .or_else(|| message.get("viewOnceMessageV2"))
            .or_else(|| message.get("viewOnceMessageV2Extension"))
            .or_else(|| message.get("documentWithCaptionMessage"))
            .and_then(|wrapper| wrapper.get("message"))
            .cloned();
        match next {
            Some(next) => message = next,
            None => break,
        }
    }
    for key in [
        "imageMessage",
        "audioMessage",
        "videoMessage",
        "ptvMessage",
        "stickerMessage",
        "documentMessage",
    ] {
        if let Some(content) = message.get(key)
            && let Some(size) = declared_size(content)
        {
            return Some(size);
        }
    }
    None
}

fn request_error_reason(error: reqwest::Error) -> String {
    if error.is_timeout() {
        "timed out".to_owned()
    } else if error.is_connect() {
        "could not connect".to_owned()
    } else {
        error.without_url().to_string()
    }
}

async fn read_bounded_body(
    mut response: reqwest::Response,
    cap: u64,
) -> Result<Option<Vec<u8>>, EvolutionError> {
    if response.content_length().is_some_and(|size| size > cap) {
        return Ok(None);
    }
    let mut raw = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| EvolutionError::Network(request_error_reason(error)))?
    {
        if raw.len() as u64 + chunk.len() as u64 > cap {
            return Ok(None);
        }
        raw.extend_from_slice(&chunk);
    }
    Ok(Some(raw))
}

struct DecodedMeta {
    mime: String,
    name: Option<String>,
}

impl EvolutionClient {
    pub async fn download_attachment_file(
        &self,
        attachment: &AttachmentToDownload,
        cap: u64,
    ) -> Result<DownloadedMediaFile, TransferError> {
        if let Some(declared) = attachment.declared_size
            && declared > cap
        {
            return Err(EvolutionError::AttachmentTooLarge {
                bytes: declared,
                cap,
            }
            .into());
        }
        self.download_message_file(
            &attachment.message_id,
            &attachment.data,
            attachment.declared_size,
            cap,
        )
        .await
    }

    pub async fn download_message_file(
        &self,
        message_id: &str,
        data: &Value,
        declared_size: Option<u64>,
        cap: u64,
    ) -> Result<DownloadedMediaFile, TransferError> {
        let id_in_key = data
            .get("key")
            .and_then(|key| key.get("id"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        if id_in_key != message_id {
            return Err(EvolutionError::InvalidResponse(
                "the requested id is not the one of the message sent in `data`".to_owned(),
            )
            .into());
        }
        let declared = declared_size.or_else(|| declared_size_in_data(data));
        if let Some(declared) = declared
            && declared > cap
        {
            return Err(EvolutionError::AttachmentTooLarge {
                bytes: declared,
                cap,
            }
            .into());
        }
        let config = &self.0.config;
        let formula = attachment_timeout(declared.unwrap_or(cap));
        let mut base_timeout = formula.min(config.download_timeout);
        if config.timeout < TEXT_TIMEOUT {
            base_timeout = base_timeout.min(config.timeout);
        }
        if let Some(override_timeout) = config.attachment_timeout {
            base_timeout = base_timeout.min(override_timeout);
        }
        let deadline = tokio::time::Instant::now() + config.download_budget;
        let mut last: Option<EvolutionError> = None;
        for attempt_number in 0..=MEDIA_DOWNLOAD_RETRIES {
            if attempt_number > 0 {
                let delay = retry_delay(config.retry_delay, attempt_number);
                let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                if remaining <= delay {
                    break;
                }
                tokio::time::sleep(delay).await;
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            let attempt_timeout = base_timeout.min(remaining);
            match self
                .download_attempt(message_id, data, cap, declared, attempt_timeout)
                .await
            {
                Ok(file) => return Ok(file),
                Err(TransferError::Evolution(EvolutionError::Response { status, message }))
                    if is_expired_attachment(status, &message) =>
                {
                    return Err(EvolutionError::AttachmentExpired(message).into());
                }
                Err(TransferError::Evolution(error)) => {
                    let repeat = is_transient_download_error(&error);
                    last = Some(error);
                    if !repeat {
                        return Err(last.map(TransferError::from).unwrap_or_else(|| {
                            EvolutionError::Network("unknown".to_owned()).into()
                        }));
                    }
                }
                Err(other) => return Err(other),
            }
        }
        Err(last.map(TransferError::from).unwrap_or_else(|| {
            EvolutionError::Network("the call was never made".to_owned()).into()
        }))
    }

    async fn download_attempt(
        &self,
        message_id: &str,
        data: &Value,
        cap: u64,
        declared: Option<u64>,
        timeout: Duration,
    ) -> Result<DownloadedMediaFile, TransferError> {
        self.count_attempt(Operation::DownloadAttachment);
        let config = &self.0.config;
        let body_cap = attachment_body_cap(cap);
        let path = format!("/chat/getBase64FromMediaMessage/{}", config.instance);
        let url = format!("{}{}", config.url_base, path);
        let mut permit = TransferPermit::acquire(&config.url_base, declared).await;
        let headers = self
            .base_headers(HeaderValue::from_static("application/json"))
            .map_err(TransferError::Evolution)?;
        let request = self
            .0
            .http
            .request(Method::POST, &url)
            .headers(headers)
            .timeout(timeout)
            .json(&serde_json::json!({"message": data}));
        let response = match request.send().await {
            Ok(response) => response,
            Err(error) => {
                self.count_failure();
                return Err(EvolutionError::Network(request_error_reason(error)).into());
            }
        };
        let status = response.status();
        if !status.is_success() {
            let raw = match read_bounded_body(response, body_cap).await {
                Ok(Some(raw)) => raw,
                Ok(None) => {
                    self.count_failure();
                    return Err(EvolutionError::Response {
                        status: status.as_u16(),
                        message: "the error response exceeded the accepted size".to_owned(),
                    }
                    .into());
                }
                Err(error) => {
                    self.count_failure();
                    return Err(error.into());
                }
            };
            self.count_failure();
            let text = String::from_utf8_lossy(&raw);
            let body: Value = if text.trim().is_empty() {
                Value::Null
            } else {
                serde_json::from_str(&text).unwrap_or(Value::Null)
            };
            return Err(EvolutionError::Response {
                status: status.as_u16(),
                message: provider_message(&body, status.as_u16(), config.api_key()),
            }
            .into());
        }
        if response
            .content_length()
            .is_some_and(|size| size > body_cap)
        {
            self.count_failure();
            return Err(EvolutionError::ResponseTooLarge { cap: body_cap }.into());
        }
        let dir = config.temp_dir.clone().unwrap_or_else(std::env::temp_dir);
        let (temp_path, file) = create_temp_file(&dir)?;
        let mut parser = MediaParser::new(file, cap);
        let result = decode_media_response(response, &mut parser, body_cap, &mut permit).await;
        let over_limit = parser.over_limit;
        let total_decoded = parser.total_decoded;
        let meta = DecodedMeta {
            mime: parser.final_mime(),
            name: parser.final_name(),
        };
        let _ = parser.file.flush().await;
        let outcome = match result {
            Ok(()) => {
                if over_limit {
                    Err(EvolutionError::AttachmentTooLarge {
                        bytes: total_decoded,
                        cap,
                    }
                    .into())
                } else {
                    Ok(meta)
                }
            }
            Err(TransferError::Evolution(error @ EvolutionError::ResponseTooLarge { .. }))
            | Err(TransferError::Evolution(error @ EvolutionError::Network(_))) => {
                self.count_failure();
                Err(TransferError::Evolution(error))
            }
            Err(other) => Err(other),
        };
        drop(parser);
        match outcome {
            Ok(meta) => Ok(DownloadedMediaFile {
                path: Some(temp_path),
                mime: meta.mime,
                name: meta.name,
                size_bytes: total_decoded,
                message_id: message_id.to_owned(),
            }),
            Err(error) => {
                let _ = std::fs::remove_file(&temp_path);
                Err(error)
            }
        }
    }

    pub async fn send_media_file(
        &self,
        number: &str,
        path: &Path,
        mime: &str,
        name: &str,
        caption: Option<&str>,
    ) -> Result<Option<String>, TransferError> {
        self.send_media_file_with_cap(
            number,
            path,
            mime,
            name,
            caption,
            self.0.config.attachment_cap,
        )
        .await
    }

    pub async fn send_media_file_with_cap(
        &self,
        number: &str,
        path: &Path,
        mime: &str,
        name: &str,
        caption: Option<&str>,
        cap: u64,
    ) -> Result<Option<String>, TransferError> {
        self.send_media_file_with_quote(number, path, mime, name, caption, cap, None)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn send_media_file_with_quote(
        &self,
        number: &str,
        path: &Path,
        mime: &str,
        name: &str,
        caption: Option<&str>,
        cap: u64,
        reply: Option<&OutboundReply>,
    ) -> Result<Option<String>, TransferError> {
        let number = number.trim();
        if number.is_empty() {
            return Err(EvolutionError::InvalidConfiguration(
                "send without a destination number".to_owned(),
            )
            .into());
        }
        let metadata =
            tokio::fs::metadata(path)
                .await
                .map_err(|error| EvolutionError::BlobUnreadable {
                    blob: path.display().to_string(),
                    reason: error.to_string(),
                })?;
        if !metadata.is_file() {
            return Err(EvolutionError::BlobUnreadable {
                blob: path.display().to_string(),
                reason: "not a regular file".to_owned(),
            }
            .into());
        }
        let size = metadata.len();
        if size > cap {
            return Err(EvolutionError::AttachmentTooLarge { bytes: size, cap }.into());
        }
        if size == 0 {
            return Err(EvolutionError::InvalidConfiguration("empty file send".to_owned()).into());
        }
        let mime = normalized_mime(mime);
        let name = normalized_name(name, mime);
        let quoted_fields = match reply {
            Some(reply) => Some(self.reply_quoted_multipart_fields(reply, number).await?),
            None => None,
        };
        let media_type = outbound_media_type(mime, &name);
        let timeout = self.attachment_transfer_timeout(size);
        let operation = "send_media";
        let _permit = TransferPermit::acquire(&self.0.config.url_base, Some(size)).await;
        let boundary = multipart_boundary();
        let preamble = multipart_preamble(
            number,
            media_type.as_str(),
            mime,
            &name,
            caption,
            &boundary,
            quoted_fields.as_deref().unwrap_or(&[]),
        )?;
        let epilogue = format!("\r\n--{boundary}--\r\n").into_bytes();
        let total_length = preamble.len() as u64 + size + epilogue.len() as u64;
        let content_type =
            HeaderValue::from_str(&format!("multipart/form-data; boundary={boundary}")).map_err(
                |_| EvolutionError::InvalidConfiguration("invalid multipart boundary".to_owned()),
            )?;
        let mut headers = self
            .base_headers(content_type)
            .map_err(TransferError::Evolution)?;
        headers.insert(
            CONTENT_LENGTH,
            HeaderValue::from_str(&total_length.to_string()).map_err(|_| {
                EvolutionError::InvalidConfiguration("invalid content length".to_owned())
            })?,
        );
        let started = Arc::new(AtomicBool::new(false));
        let stream_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let body = multipart_body(
            preamble,
            path.to_path_buf(),
            size,
            epilogue,
            Arc::clone(&started),
            Arc::clone(&stream_error),
        );
        let request_path = format!("/message/sendMedia/{}", self.0.config.instance);
        let url = format!("{}{}", self.0.config.url_base, request_path);
        self.count_attempt(Operation::SendAttachment);
        let response = match self
            .0
            .http
            .request(Method::POST, &url)
            .headers(headers)
            .timeout(timeout)
            .body(body)
            .send()
            .await
        {
            Ok(response) => response,
            Err(error) => {
                self.count_failure();
                if let Some(reason) = stream_error.lock().ok().and_then(|slot| slot.clone()) {
                    return Err(EvolutionError::BlobUnreadable {
                        blob: path.display().to_string(),
                        reason,
                    }
                    .into());
                }
                if started.load(Ordering::SeqCst) {
                    return Err(TransferError::unknown_outcome(operation, timeout));
                }
                return Err(EvolutionError::Network(request_error_reason(error)).into());
            }
        };
        let status = response.status();
        let raw = match read_bounded_body(response, DEFAULT_BODY_CAP).await {
            Ok(Some(raw)) => raw,
            Ok(None) => {
                self.count_failure();
                return Err(EvolutionError::ResponseTooLarge {
                    cap: DEFAULT_BODY_CAP,
                }
                .into());
            }
            Err(EvolutionError::Network(reason))
                if reason == "timed out" && started.load(Ordering::SeqCst) =>
            {
                self.count_failure();
                return Err(TransferError::unknown_outcome(operation, timeout));
            }
            Err(error) => {
                self.count_failure();
                return Err(error.into());
            }
        };
        let text = String::from_utf8_lossy(&raw);
        let body: Value = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::Null)
        };
        if !status.is_success() {
            self.count_failure();
            return Err(EvolutionError::Response {
                status: status.as_u16(),
                message: provider_message(&body, status.as_u16(), self.0.config.api_key()),
            }
            .into());
        }
        Ok(sent_message_id(&body))
    }
}

fn multipart_boundary() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let sequence = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!(
        "poph-evolution-{:x}-{:x}-{sequence:x}",
        std::process::id(),
        nanos
    )
}

fn sanitize_header_value(value: &str) -> String {
    value
        .chars()
        .filter(|character| !matches!(character, '\r' | '\n'))
        .collect()
}

fn sanitize_filename(name: &str) -> String {
    sanitize_header_value(name)
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

fn multipart_preamble(
    number: &str,
    media_type: &str,
    mime: &str,
    name: &str,
    caption: Option<&str>,
    boundary: &str,
    quoted_fields: &[(String, String)],
) -> Result<Vec<u8>, EvolutionError> {
    let mut head = String::new();
    let mut field = |name: &str, value: &str| {
        head.push_str(&format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
        ));
    };
    field("number", number);
    field("mediatype", media_type);
    field("mimetype", sanitize_header_value(mime).as_str());
    field("fileName", name);
    if let Some(caption) = caption.filter(|caption| !caption.trim().is_empty()) {
        field("caption", truncate_caption(caption).as_str());
    }
    for (name, value) in quoted_fields {
        field(name, value);
    }
    let file_mime = sanitize_header_value(mime);
    let file_mime = if file_mime.trim().is_empty() {
        "application/octet-stream".to_owned()
    } else {
        file_mime
    };
    head.push_str(&format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{}\"\r\nContent-Type: {file_mime}\r\n\r\n",
        sanitize_filename(name)
    ));
    Ok(head.into_bytes())
}

fn record_stream_error(slot: &Arc<Mutex<Option<String>>>, reason: String) {
    if let Ok(mut guard) = slot.lock()
        && guard.is_none()
    {
        *guard = Some(reason);
    }
}

fn multipart_body(
    preamble: Vec<u8>,
    path: PathBuf,
    size: u64,
    epilogue: Vec<u8>,
    started: Arc<AtomicBool>,
    stream_error: Arc<Mutex<Option<String>>>,
) -> Body {
    struct State {
        preamble: Option<Vec<u8>>,
        file: Option<tokio::fs::File>,
        path: PathBuf,
        remaining: u64,
        epilogue: Option<Vec<u8>>,
        started: Arc<AtomicBool>,
        stream_error: Arc<Mutex<Option<String>>>,
    }
    let state = State {
        preamble: Some(preamble),
        file: None,
        path,
        remaining: size,
        epilogue: Some(epilogue),
        started,
        stream_error,
    };
    let upload = stream::unfold(state, |mut state| async move {
        if let Some(preamble) = state.preamble.take() {
            state.started.store(true, Ordering::SeqCst);
            return Some((Ok::<Vec<u8>, std::io::Error>(preamble), state));
        }
        if state.remaining > 0 {
            if state.file.is_none() {
                match tokio::fs::File::open(&state.path).await {
                    Ok(file) => state.file = Some(file),
                    Err(error) => {
                        let reason = format!("could not open the file: {error}");
                        record_stream_error(&state.stream_error, reason.clone());
                        return Some((
                            Err(std::io::Error::new(std::io::ErrorKind::NotFound, reason)),
                            state,
                        ));
                    }
                }
            }
            let wanted = state.remaining.min(UPLOAD_CHUNK_BYTES as u64) as usize;
            let mut buffer = vec![0u8; wanted];
            let file = state.file.as_mut()?;
            match file.read(&mut buffer).await {
                Ok(0) => {
                    let reason = "the file ended before the declared size".to_owned();
                    record_stream_error(&state.stream_error, reason.clone());
                    return Some((
                        Err(std::io::Error::new(
                            std::io::ErrorKind::UnexpectedEof,
                            reason,
                        )),
                        state,
                    ));
                }
                Ok(read) => {
                    buffer.truncate(read);
                    state.remaining -= read as u64;
                    state.started.store(true, Ordering::SeqCst);
                    return Some((Ok(buffer), state));
                }
                Err(error) => {
                    let reason = format!("could not read the file: {error}");
                    record_stream_error(&state.stream_error, reason.clone());
                    return Some((Err(std::io::Error::other(reason)), state));
                }
            }
        }
        if let Some(epilogue) = state.epilogue.take() {
            state.started.store(true, Ordering::SeqCst);
            return Some((Ok(epilogue), state));
        }
        None
    });
    Body::wrap_stream(upload)
}

struct BodyReader {
    response: reqwest::Response,
    buffer: Vec<u8>,
    position: usize,
    consumed: u64,
    raw_cap: u64,
    eof: bool,
}

impl BodyReader {
    fn new(response: reqwest::Response, raw_cap: u64) -> Self {
        Self {
            response,
            buffer: Vec::new(),
            position: 0,
            consumed: 0,
            raw_cap,
            eof: false,
        }
    }

    async fn fill(&mut self) -> Result<bool, TransferError> {
        if self.position < self.buffer.len() {
            return Ok(true);
        }
        if self.eof {
            return Ok(false);
        }
        loop {
            match self.response.chunk().await {
                Ok(Some(chunk)) => {
                    if self.consumed + chunk.len() as u64 > self.raw_cap {
                        return Err(EvolutionError::ResponseTooLarge { cap: self.raw_cap }.into());
                    }
                    self.consumed += chunk.len() as u64;
                    self.buffer.clear();
                    self.buffer.extend_from_slice(&chunk);
                    self.position = 0;
                    if !self.buffer.is_empty() {
                        return Ok(true);
                    }
                }
                Ok(None) => {
                    self.eof = true;
                    return Ok(false);
                }
                Err(error) => {
                    return Err(EvolutionError::Network(request_error_reason(error)).into());
                }
            }
        }
    }

    async fn peek(&mut self) -> Result<Option<u8>, TransferError> {
        if !self.fill().await? {
            return Ok(None);
        }
        Ok(Some(self.buffer[self.position]))
    }

    fn consume(&mut self) {
        self.position += 1;
    }

    async fn expect(&mut self, expected: u8, what: &str) -> Result<(), TransferError> {
        match self.peek().await? {
            Some(byte) if byte == expected => {
                self.consume();
                Ok(())
            }
            _ => Err(EvolutionError::InvalidResponse(format!(
                "malformed media response: expected {what}"
            ))
            .into()),
        }
    }

    fn remaining(&self) -> &[u8] {
        &self.buffer[self.position..]
    }

    fn advance(&mut self, count: usize) {
        self.position += count;
    }
}

fn malformed(reason: &str) -> TransferError {
    EvolutionError::InvalidResponse(format!("malformed media response: {reason}")).into()
}

fn truncated() -> TransferError {
    EvolutionError::InvalidResponse("the media response ended inside a JSON value".to_owned())
        .into()
}

async fn skip_ws(reader: &mut BodyReader) -> Result<(), TransferError> {
    loop {
        if !reader.fill().await? {
            return Ok(());
        }
        let count = {
            let slice = reader.remaining();
            let mut count = 0;
            while count < slice.len() && matches!(slice[count], b' ' | b'\n' | b'\r' | b'\t') {
                count += 1;
            }
            count
        };
        if count == 0 {
            return Ok(());
        }
        reader.advance(count);
    }
}

async fn parse_hex4(reader: &mut BodyReader) -> Result<u16, TransferError> {
    let mut value = 0u16;
    for _ in 0..4 {
        let byte = reader.peek().await?.ok_or_else(truncated)?;
        let digit = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            b'A'..=b'F' => byte - b'A' + 10,
            _ => return Err(malformed("invalid unicode escape")),
        };
        reader.consume();
        value = (value << 4) | u16::from(digit);
    }
    Ok(value)
}

async fn parse_escape(
    reader: &mut BodyReader,
    output: &mut [u8; 4],
) -> Result<usize, TransferError> {
    let escaped = reader.peek().await?.ok_or_else(truncated)?;
    reader.consume();
    let byte = match escaped {
        b'"' => b'"',
        b'\\' => b'\\',
        b'/' => b'/',
        b'b' => 0x08,
        b'f' => 0x0c,
        b'n' => b'\n',
        b'r' => b'\r',
        b't' => b'\t',
        b'u' => {
            let first = parse_hex4(reader).await?;
            let code = if (0xD800..=0xDBFF).contains(&first) {
                reader.expect(b'\\', "'\\\\'").await?;
                reader.expect(b'u', "'u'").await?;
                let second = parse_hex4(reader).await?;
                if !(0xDC00..=0xDFFF).contains(&second) {
                    return Err(malformed("invalid unicode surrogate"));
                }
                0x10000 + (((u32::from(first) - 0xD800) << 10) | (u32::from(second) - 0xDC00))
            } else if (0xDC00..=0xDFFF).contains(&first) {
                return Err(malformed("invalid unicode surrogate"));
            } else {
                u32::from(first)
            };
            let character = char::from_u32(code).unwrap_or('\u{FFFD}');
            let mut buffer = [0u8; 4];
            let encoded = character.encode_utf8(&mut buffer).as_bytes();
            output[..encoded.len()].copy_from_slice(encoded);
            return Ok(encoded.len());
        }
        _ => return Err(malformed("invalid escape sequence")),
    };
    output[0] = byte;
    Ok(1)
}

async fn parse_json_string<F>(
    reader: &mut BodyReader,
    limit: usize,
    mut emit: F,
) -> Result<(), TransferError>
where
    F: FnMut(&[u8]) -> Result<(), TransferError>,
{
    reader.expect(b'"', "'\"'").await?;
    let mut emitted = 0usize;
    loop {
        if !reader.fill().await? {
            return Err(truncated());
        }
        let run = {
            let slice = reader.remaining();
            let mut count = 0;
            while count < slice.len() {
                let byte = slice[count];
                if byte == b'"' || byte == b'\\' || byte < 0x20 {
                    break;
                }
                count += 1;
            }
            if count > 0 {
                if emitted + count > limit {
                    return Err(malformed("oversized field"));
                }
                emit(&slice[..count])?;
            }
            count
        };
        if run > 0 {
            reader.advance(run);
            emitted += run;
            continue;
        }
        let special = reader.remaining()[0];
        if special == b'"' {
            reader.consume();
            return Ok(());
        }
        if special == b'\\' {
            reader.consume();
            let mut output = [0u8; 4];
            let produced = parse_escape(reader, &mut output).await?;
            if emitted + produced > limit {
                return Err(malformed("oversized field"));
            }
            emit(&output[..produced])?;
            emitted += produced;
            continue;
        }
        return Err(malformed("control character in string"));
    }
}

async fn parse_meta_string(
    reader: &mut BodyReader,
    limit: usize,
) -> Result<Vec<u8>, TransferError> {
    let mut value = Vec::new();
    parse_json_string(reader, limit, |bytes| {
        value.extend_from_slice(bytes);
        Ok(())
    })
    .await?;
    Ok(value)
}

async fn skip_literal(reader: &mut BodyReader, literal: &[u8]) -> Result<(), TransferError> {
    for expected in literal {
        let byte = reader.peek().await?.ok_or_else(truncated)?;
        if byte != *expected {
            return Err(malformed("invalid literal"));
        }
        reader.consume();
    }
    Ok(())
}

async fn skip_number(reader: &mut BodyReader) -> Result<(), TransferError> {
    let mut digits = false;
    loop {
        let Some(byte) = reader.peek().await? else {
            break;
        };
        if matches!(byte, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
            if byte.is_ascii_digit() {
                digits = true;
            }
            reader.consume();
        } else {
            break;
        }
    }
    if !digits {
        return Err(malformed("invalid number"));
    }
    Ok(())
}

async fn skip_value(reader: &mut BodyReader, depth: usize) -> Result<(), TransferError> {
    if depth > MAX_JSON_DEPTH {
        return Err(malformed("nested too deeply"));
    }
    skip_ws(reader).await?;
    match reader.peek().await? {
        None => Err(truncated()),
        Some(b'"') => parse_json_string(reader, usize::MAX, |_| Ok(())).await,
        Some(b'{') => {
            reader.consume();
            skip_ws(reader).await?;
            if reader.peek().await? == Some(b'}') {
                reader.consume();
                return Ok(());
            }
            loop {
                skip_ws(reader).await?;
                parse_json_string(reader, usize::MAX, |_| Ok(())).await?;
                skip_ws(reader).await?;
                reader.expect(b':', "':'").await?;
                Box::pin(skip_value(reader, depth + 1)).await?;
                skip_ws(reader).await?;
                match reader.peek().await? {
                    Some(b',') => {
                        reader.consume();
                    }
                    Some(b'}') => {
                        reader.consume();
                        return Ok(());
                    }
                    None => return Err(truncated()),
                    Some(_) => return Err(malformed("invalid object separator")),
                }
            }
        }
        Some(b'[') => {
            reader.consume();
            skip_ws(reader).await?;
            if reader.peek().await? == Some(b']') {
                reader.consume();
                return Ok(());
            }
            loop {
                Box::pin(skip_value(reader, depth + 1)).await?;
                skip_ws(reader).await?;
                match reader.peek().await? {
                    Some(b',') => {
                        reader.consume();
                    }
                    Some(b']') => {
                        reader.consume();
                        return Ok(());
                    }
                    None => return Err(truncated()),
                    Some(_) => return Err(malformed("invalid array separator")),
                }
            }
        }
        Some(b't') => skip_literal(reader, b"true").await,
        Some(b'f') => skip_literal(reader, b"false").await,
        Some(b'n') => skip_literal(reader, b"null").await,
        Some(b'-' | b'0'..=b'9') => skip_number(reader).await,
        Some(_) => Err(malformed("invalid value")),
    }
}

#[derive(Default)]
struct ScopeMeta {
    mime: Option<String>,
    name: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PrefixState {
    Detect,
    DataUrl,
    Body,
}

struct MediaParser {
    file: tokio::fs::File,
    top: ScopeMeta,
    data: ScopeMeta,
    saw_data_object: bool,
    saw_base64: bool,
    prefix: PrefixState,
    prefix_buffer: Vec<u8>,
    chars: Vec<u8>,
    padded: bool,
    total_decoded: u64,
    cap: u64,
    over_limit: bool,
}

impl MediaParser {
    fn new(file: tokio::fs::File, cap: u64) -> Self {
        Self {
            file,
            top: ScopeMeta::default(),
            data: ScopeMeta::default(),
            saw_data_object: false,
            saw_base64: false,
            prefix: PrefixState::Detect,
            prefix_buffer: Vec::new(),
            chars: Vec::with_capacity(BASE64_FLUSH_BYTES + 4),
            padded: false,
            total_decoded: 0,
            cap,
            over_limit: false,
        }
    }

    fn final_mime(&self) -> String {
        let meta = if self.saw_data_object {
            &self.data
        } else {
            &self.top
        };
        meta.mime
            .clone()
            .unwrap_or_else(|| "application/octet-stream".to_owned())
    }

    fn final_name(&self) -> Option<String> {
        let meta = if self.saw_data_object {
            &self.data
        } else {
            &self.top
        };
        meta.name.clone()
    }

    async fn feed_base64(
        &mut self,
        bytes: &[u8],
        permit: &mut TransferPermit,
    ) -> Result<(), TransferError> {
        let mut index = 0usize;
        while index < bytes.len() {
            match self.prefix {
                PrefixState::Detect => {
                    let byte = bytes[index];
                    index += 1;
                    if byte.is_ascii_whitespace() {
                        continue;
                    }
                    self.prefix_buffer.push(byte);
                    let prefix = b"data:";
                    if self.prefix_buffer.len() <= prefix.len() {
                        if self.prefix_buffer.as_slice() == &prefix[..self.prefix_buffer.len()] {
                            if self.prefix_buffer.len() == prefix.len() {
                                self.prefix = PrefixState::DataUrl;
                                self.prefix_buffer.clear();
                            }
                            continue;
                        }
                        self.prefix = PrefixState::Body;
                        let pending = std::mem::take(&mut self.prefix_buffer);
                        self.append_chars(&pending)?;
                    }
                }
                PrefixState::DataUrl => {
                    let byte = bytes[index];
                    index += 1;
                    if byte == b',' {
                        self.prefix = PrefixState::Body;
                    }
                }
                PrefixState::Body => {
                    let start = index;
                    while index < bytes.len() {
                        let byte = bytes[index];
                        if byte == b'='
                            || byte == b'+'
                            || byte == b'/'
                            || byte.is_ascii_alphanumeric()
                            || byte.is_ascii_whitespace()
                        {
                            index += 1;
                        } else {
                            return Err(EvolutionError::InvalidResponse(
                                "invalid media base64: invalid symbol".to_owned(),
                            )
                            .into());
                        }
                        if self.chars.len() + (index - start) >= BASE64_FLUSH_BYTES {
                            break;
                        }
                    }
                    self.append_chars(&bytes[start..index])?;
                }
            }
            if self.chars.len() >= BASE64_FLUSH_BYTES {
                self.decode_block(permit).await?;
            }
        }
        Ok(())
    }

    fn append_chars(&mut self, bytes: &[u8]) -> Result<(), TransferError> {
        if !bytes.iter().any(|byte| byte.is_ascii_whitespace()) {
            if bytes.iter().any(|byte| {
                !matches!(byte, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'+' | b'/' | b'=')
            }) {
                return Err(EvolutionError::InvalidResponse(
                    "invalid media base64: invalid symbol".to_owned(),
                )
                .into());
            }
            self.chars.extend_from_slice(bytes);
            return Ok(());
        }
        for byte in bytes {
            if byte.is_ascii_whitespace() {
                continue;
            }
            if !matches!(byte, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'+' | b'/' | b'=') {
                return Err(EvolutionError::InvalidResponse(
                    "invalid media base64: invalid symbol".to_owned(),
                )
                .into());
            }
            self.chars.push(*byte);
        }
        Ok(())
    }

    async fn decode_block(&mut self, permit: &mut TransferPermit) -> Result<(), TransferError> {
        loop {
            if self.chars.is_empty() {
                return Ok(());
            }
            if self.padded {
                return Err(EvolutionError::InvalidResponse(
                    "invalid media base64: trailing data after padding".to_owned(),
                )
                .into());
            }
            if let Some(index) = self.chars.iter().position(|byte| *byte == b'=') {
                let quad_start = index / 4 * 4;
                let quad_end = quad_start + 4;
                if quad_end > self.chars.len() {
                    return Ok(());
                }
                if index == quad_start || index == quad_start + 1 {
                    return Err(EvolutionError::InvalidResponse(
                        "invalid media base64: invalid padding".to_owned(),
                    )
                    .into());
                }
                if self.chars.len() > quad_end {
                    return Err(EvolutionError::InvalidResponse(
                        "invalid media base64: trailing data after padding".to_owned(),
                    )
                    .into());
                }
                let decoded = base64::engine::general_purpose::STANDARD
                    .decode(&self.chars[..quad_end])
                    .map_err(|error| {
                        EvolutionError::InvalidResponse(format!("invalid media base64: {error}"))
                    })?;
                self.chars.clear();
                self.padded = true;
                self.deliver(decoded, permit).await?;
                return Ok(());
            }
            let full = self.chars.len() / 4 * 4;
            if full == 0 {
                return Ok(());
            }
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(&self.chars[..full])
                .map_err(|error| {
                    EvolutionError::InvalidResponse(format!("invalid media base64: {error}"))
                })?;
            self.chars.drain(..full);
            self.deliver(decoded, permit).await?;
            if self.chars.len() < 4 {
                return Ok(());
            }
        }
    }

    async fn finish_base64(&mut self, permit: &mut TransferPermit) -> Result<(), TransferError> {
        match self.prefix {
            PrefixState::Detect => {
                if !self.prefix_buffer.is_empty() {
                    let pending = std::mem::take(&mut self.prefix_buffer);
                    self.append_chars(&pending)?;
                }
                self.prefix = PrefixState::Body;
            }
            PrefixState::DataUrl => {
                return Err(EvolutionError::InvalidResponse(
                    "invalid media base64: incomplete data url".to_owned(),
                )
                .into());
            }
            PrefixState::Body => {}
        }
        self.decode_block(permit).await?;
        if !self.chars.is_empty() {
            return Err(EvolutionError::InvalidResponse(
                "invalid media base64: invalid length".to_owned(),
            )
            .into());
        }
        Ok(())
    }

    async fn deliver(
        &mut self,
        decoded: Vec<u8>,
        permit: &mut TransferPermit,
    ) -> Result<(), TransferError> {
        if decoded.is_empty() {
            return Ok(());
        }
        let start = self.total_decoded;
        let end = start.saturating_add(decoded.len() as u64);
        self.total_decoded = end;
        if self.over_limit || end > self.cap {
            self.over_limit = true;
            if !permit.is_large() && end > LARGE_TRANSFER_BYTES {
                permit.promote_large().await;
            }
            return Ok(());
        }
        if !permit.is_large() && end > LARGE_TRANSFER_BYTES {
            let mut offset = 0usize;
            if start < LARGE_TRANSFER_BYTES {
                let cut = (LARGE_TRANSFER_BYTES - start) as usize;
                self.file
                    .write_all(&decoded[..cut])
                    .await
                    .map_err(write_error)?;
                offset = cut;
            }
            permit.promote_large().await;
            if offset < decoded.len() {
                self.file
                    .write_all(&decoded[offset..])
                    .await
                    .map_err(write_error)?;
            }
            return Ok(());
        }
        self.file.write_all(&decoded).await.map_err(write_error)?;
        Ok(())
    }
}

fn write_error(error: std::io::Error) -> TransferError {
    TransferError::Io {
        operation: "write temporary media file".to_owned(),
        reason: error.to_string(),
    }
}

async fn parse_base64_string(
    reader: &mut BodyReader,
    parser: &mut MediaParser,
    permit: &mut TransferPermit,
) -> Result<(), TransferError> {
    reader.expect(b'"', "'\"'").await?;
    loop {
        if !reader.fill().await? {
            return Err(truncated());
        }
        let (run, done, escape) = {
            let slice = reader.remaining();
            let mut count = 0;
            while count < slice.len() {
                let byte = slice[count];
                if byte == b'"' || byte == b'\\' || byte < 0x20 {
                    break;
                }
                count += 1;
            }
            (
                count,
                count < slice.len() && slice[count] == b'"',
                count < slice.len() && slice[count] == b'\\',
            )
        };
        if run > 0 {
            parser
                .feed_base64(&reader.remaining()[..run], permit)
                .await?;
            reader.advance(run);
            continue;
        }
        if done {
            reader.consume();
            parser.finish_base64(permit).await?;
            return Ok(());
        }
        if escape {
            reader.consume();
            let mut output = [0u8; 4];
            let produced = parse_escape(reader, &mut output).await?;
            parser.feed_base64(&output[..produced], permit).await?;
            continue;
        }
        return Err(malformed("control character in string"));
    }
}

async fn parse_media_object(
    reader: &mut BodyReader,
    parser: &mut MediaParser,
    permit: &mut TransferPermit,
    in_data: bool,
    depth: usize,
) -> Result<(), TransferError> {
    if depth > MAX_JSON_DEPTH {
        return Err(malformed("nested too deeply"));
    }
    reader.expect(b'{', "'{'").await?;
    skip_ws(reader).await?;
    if reader.peek().await? == Some(b'}') {
        reader.consume();
        return Ok(());
    }
    loop {
        skip_ws(reader).await?;
        let key = parse_meta_string(reader, 1024).await?;
        skip_ws(reader).await?;
        reader.expect(b':', "':'").await?;
        skip_ws(reader).await?;
        let is_string = reader.peek().await? == Some(b'"');
        match key.as_slice() {
            b"base64" if is_string => {
                if parser.saw_base64 {
                    return Err(malformed("repeated base64 field"));
                }
                parser.saw_base64 = true;
                parse_base64_string(reader, parser, permit).await?;
            }
            b"mimetype" if is_string => {
                let value = parse_meta_string(reader, META_LIMIT).await?;
                let text = String::from_utf8_lossy(&value).into_owned();
                if in_data {
                    parser.data.mime = Some(text);
                } else {
                    parser.top.mime = Some(text);
                }
            }
            b"fileName" if is_string => {
                let value = parse_meta_string(reader, META_LIMIT).await?;
                let text = String::from_utf8_lossy(&value).into_owned();
                if in_data {
                    parser.data.name = Some(text);
                } else {
                    parser.top.name = Some(text);
                }
            }
            b"data" if !in_data && reader.peek().await? == Some(b'{') => {
                parser.saw_data_object = true;
                Box::pin(parse_media_object(reader, parser, permit, true, depth + 1)).await?;
            }
            _ => skip_value(reader, depth).await?,
        }
        skip_ws(reader).await?;
        match reader.peek().await? {
            Some(b',') => {
                reader.consume();
            }
            Some(b'}') => {
                reader.consume();
                return Ok(());
            }
            None => return Err(truncated()),
            Some(_) => return Err(malformed("invalid object separator")),
        }
    }
}

async fn decode_media_response(
    response: reqwest::Response,
    parser: &mut MediaParser,
    raw_cap: u64,
    permit: &mut TransferPermit,
) -> Result<(), TransferError> {
    let mut reader = BodyReader::new(response, raw_cap);
    skip_ws(&mut reader).await?;
    match reader.peek().await? {
        None => {
            return Err(EvolutionError::InvalidResponse(
                "the response does not carry the media in `base64`".to_owned(),
            )
            .into());
        }
        Some(b'{') => parse_media_object(&mut reader, parser, permit, false, 0).await?,
        Some(_) => return Err(malformed("the response is not a JSON object")),
    }
    skip_ws(&mut reader).await?;
    if reader.peek().await?.is_some() {
        return Err(malformed("trailing data after the response"));
    }
    if !parser.saw_base64 {
        return Err(EvolutionError::InvalidResponse(
            "the response does not carry the media in `base64`".to_owned(),
        )
        .into());
    }
    Ok(())
}
