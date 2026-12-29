use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{ConnectInfo, Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Router};
use futures::StreamExt;
use poph_media::{MediaStore, MediaStream};
use poph_store::{AttachmentRecord, DocumentLink, NewDocumentLink, Store, TransitionOutcome};
use poph_types::{AttachmentId, HarnessConfig, OrgId};
use rand_core::RngCore;

use crate::state::ServerState;

pub const LINK_CODE_BYTES: usize = 32;
pub const RATE_LIMIT_PER_MINUTE: u32 = 60;
const MAX_TOKEN_CHARS: usize = 128;
const MAX_BUCKETS: usize = 4096;
const NAME_LIMIT: usize = 200;

const UNAVAILABLE_PAGE: &str = "<!doctype html>
<html lang=\"pt-BR\">
<head>
<meta charset=\"utf-8\">
<meta name=\"robots\" content=\"noindex\">
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">
<title>Link indispon\u{ed}vel · Link unavailable</title>
</head>
<body>
<h1>Link indispon\u{ed}vel</h1>
<p>Este link n\u{e3}o est\u{e1} dispon\u{ed}vel. Talvez tenha expirado ou sido removido.</p>
<hr>
<h1 lang=\"en-US\">Link unavailable</h1>
<p lang=\"en-US\">This link is not available. It may have expired or been removed.</p>
</body>
</html>
";

pub fn routes() -> Router<ServerState> {
    let limiter = Arc::new(LinkLimiter::new(RATE_LIMIT_PER_MINUTE));
    Router::new()
        .route("/d/{token}", get(show))
        .layer(Extension(limiter))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedLink {
    pub code: String,
    pub link: DocumentLink,
}

pub fn generate_code() -> String {
    let mut bytes = [0u8; LINK_CODE_BYTES];
    rand_core::OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn hash_code(code: &str) -> String {
    poph_files::blob::sha256_hex(code.as_bytes())
}

pub fn create_link(
    store: &Store,
    config: &HarnessConfig,
    org: OrgId,
    attachment_id: AttachmentId,
) -> TransitionOutcome<CreatedLink> {
    let code = generate_code();
    let now = store.now();
    let link = store.document_links().create(
        org,
        NewDocumentLink {
            attachment_id,
            code_hash: hash_code(&code),
            expires_at: now.saturating_add(config.documents.link_ttl_ms()),
        },
    )?;
    Ok(CreatedLink { code, link })
}

pub fn public_url(config: &HarnessConfig, code: &str) -> Option<String> {
    let base = config.documents.public_base()?;
    Some(format!("{base}/d/{code}"))
}

#[derive(Debug)]
struct Bucket {
    tokens: f64,
    last: Instant,
}

#[derive(Debug)]
pub struct LinkLimiter {
    per_minute: u32,
    buckets: Mutex<HashMap<String, Bucket>>,
}

impl LinkLimiter {
    pub fn new(per_minute: u32) -> Self {
        Self {
            per_minute,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    pub fn take(&self, origin: &str) -> Option<u64> {
        self.take_at(origin, Instant::now())
    }

    pub fn take_at(&self, origin: &str, now: Instant) -> Option<u64> {
        let capacity = f64::from(self.per_minute.max(1));
        let mut guard = self
            .buckets
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if guard.len() >= MAX_BUCKETS && !guard.contains_key(origin) {
            guard.retain(|_, bucket| {
                now.saturating_duration_since(bucket.last) < Duration::from_secs(120)
            });
        }
        let bucket = guard.entry(origin.to_owned()).or_insert_with(|| Bucket {
            tokens: capacity,
            last: now,
        });
        let elapsed = now.saturating_duration_since(bucket.last).as_secs_f64();
        bucket.tokens = (bucket.tokens + elapsed * capacity / 60.0).min(capacity);
        bucket.last = now;
        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            None
        } else {
            let rate = capacity / 60.0;
            let needed = 1.0 - bucket.tokens;
            Some((needed / rate).ceil().max(1.0) as u64)
        }
    }
}

enum Loaded {
    Document {
        stream: MediaStream,
        size: u64,
        name: String,
    },
    Unavailable(&'static str),
}

async fn load(state: &ServerState, token: &str) -> Loaded {
    if token.is_empty() || token.len() > MAX_TOKEN_CHARS {
        return Loaded::Unavailable("invalid_token");
    }
    let code_hash = hash_code(token);
    let link = match state
        .store
        .document_links()
        .resolve(&code_hash, state.store.now())
    {
        Ok(Some(link)) => link,
        Ok(None) => return Loaded::Unavailable("unresolved"),
        Err(error) => {
            tracing::error!(
                target: "poph_server::documents",
                outcome = "lookup_failed",
                error = %error,
                "public document link lookup failed"
            );
            return Loaded::Unavailable("lookup_failed");
        }
    };
    let attachment = match state
        .store
        .media()
        .attachment(link.org_id, link.attachment_id)
    {
        Ok(Some(attachment)) => attachment,
        Ok(None) => return Loaded::Unavailable("attachment_missing"),
        Err(error) => {
            tracing::error!(
                target: "poph_server::documents",
                outcome = "attachment_lookup_failed",
                error = %error,
                "public document link attachment lookup failed"
            );
            return Loaded::Unavailable("attachment_lookup_failed");
        }
    };
    let Some((stream, size)) = open_attachment(state, link.org_id, &attachment).await else {
        return Loaded::Unavailable("content_unavailable");
    };
    Loaded::Document {
        stream,
        size,
        name: attachment.name,
    }
}

async fn open_attachment(
    state: &ServerState,
    org: OrgId,
    attachment: &AttachmentRecord,
) -> Option<(MediaStream, u64)> {
    let limit = state.media_limit();
    let remote = state.media();
    let local = MediaStore::disk(state.config.blobs());
    let stores = if attachment.stored_at.is_some() {
        [remote, local]
    } else {
        [local, remote]
    };
    for store in stores {
        let Ok(size) = store.size(org, &attachment.sha256).await else {
            continue;
        };
        if size > limit {
            continue;
        }
        let Ok(stream) = store.open_stream(org, &attachment.sha256, None).await else {
            continue;
        };
        return Some((stream, size));
    }
    None
}

fn trusted_proxy(address: std::net::IpAddr) -> bool {
    match address {
        std::net::IpAddr::V4(ip) => ip.is_loopback() || ip.is_private(),
        std::net::IpAddr::V6(ip) => ip.is_loopback(),
    }
}

fn origin_of(request: &Request) -> String {
    let Some(ConnectInfo(address)) = request
        .extensions()
        .get::<ConnectInfo<std::net::SocketAddr>>()
    else {
        return "unknown".to_owned();
    };
    let peer = address.ip();
    if trusted_proxy(peer)
        && let Some(forwarded) = request
            .headers()
            .get("x-forwarded-for")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| {
                value
                    .split(',')
                    .map(str::trim)
                    .rfind(|part| !part.is_empty())
            })
            .and_then(|value| value.parse::<std::net::IpAddr>().ok())
    {
        return forwarded.to_string();
    }
    peer.to_string()
}

fn apply_link_headers(headers: &mut HeaderMap) {
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert("x-robots-tag", HeaderValue::from_static("noindex"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; sandbox"),
    );
}

fn unavailable_page(status: StatusCode, retry_after: Option<u64>) -> Response {
    let mut response = Response::new(Body::from(UNAVAILABLE_PAGE));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    if let Ok(value) = HeaderValue::from_str(&UNAVAILABLE_PAGE.len().to_string()) {
        headers.insert(header::CONTENT_LENGTH, value);
    }
    apply_link_headers(headers);
    if let Some(seconds) = retry_after
        && let Ok(value) = HeaderValue::from_str(&seconds.to_string())
    {
        headers.insert(header::RETRY_AFTER, value);
    }
    response
}

fn document_response(stream: MediaStream, size: u64, name: &str) -> Response {
    let body = Body::from_stream(stream.stream.map(|item| match item {
        Ok(bytes) => Ok(bytes),
        Err(error) => Err(std::io::Error::other(error.to_string())),
    }));
    let mut response = Response::new(body);
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/pdf"),
    );
    headers.insert(header::CONTENT_DISPOSITION, disposition(name));
    if let Ok(value) = HeaderValue::from_str(&size.to_string()) {
        headers.insert(header::CONTENT_LENGTH, value);
    }
    apply_link_headers(headers);
    response
}

fn disposition(name: &str) -> HeaderValue {
    let (ascii, utf8) = filename_parts(name);
    HeaderValue::from_str(&format!(
        "inline; filename=\"{ascii}\"; filename*=UTF-8''{utf8}"
    ))
    .unwrap_or_else(|_| HeaderValue::from_static("inline"))
}

fn filename_parts(name: &str) -> (String, String) {
    let cut: String = name
        .chars()
        .filter(|character| !character.is_control())
        .take(NAME_LIMIT)
        .collect();
    let ascii: String = cut
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric()
                || matches!(character, '.' | '-' | '_' | ' ' | '(' | ')')
            {
                character
            } else {
                '_'
            }
        })
        .collect();
    let ascii = ascii.trim().trim_matches('.').trim().to_owned();
    let ascii = if ascii.is_empty() {
        "document.pdf".to_owned()
    } else {
        ascii
    };
    let utf8 = percent_encoding(cut.trim());
    let utf8 = if utf8.is_empty() {
        "document.pdf".to_owned()
    } else {
        utf8
    };
    (ascii, utf8)
}

fn percent_encoding(name: &str) -> String {
    let mut output = String::with_capacity(name.len());
    for byte in name.trim().as_bytes() {
        let attr_char = byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'!' | b'#' | b'$' | b'&' | b'+' | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~'
            );
        if attr_char {
            output.push(*byte as char);
        } else {
            output.push_str(&format!("%{byte:02X}"));
        }
    }
    output
}

pub async fn show(
    State(state): State<ServerState>,
    Extension(limiter): Extension<Arc<LinkLimiter>>,
    Path(token): Path<String>,
    request: Request,
) -> Response {
    let started = Instant::now();
    let origin = origin_of(&request);
    if let Some(retry_after) = limiter.take(&origin) {
        tracing::info!(
            target: "poph_server::documents",
            outcome = "rate_limited",
            retry_after_seconds = retry_after,
            "public document link request rate limited"
        );
        return unavailable_page(StatusCode::TOO_MANY_REQUESTS, Some(retry_after));
    }
    match load(&state, &token).await {
        Loaded::Document { stream, size, name } => {
            tracing::info!(
                target: "poph_server::documents",
                outcome = "served",
                size_bytes = size,
                latency_ms = started.elapsed().as_millis(),
                "public document link served"
            );
            document_response(stream, size, &name)
        }
        Loaded::Unavailable(reason) => {
            tracing::info!(
                target: "poph_server::documents",
                outcome = reason,
                latency_ms = started.elapsed().as_millis(),
                "public document link unavailable"
            );
            unavailable_page(StatusCode::NOT_FOUND, None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_is_256_bits_of_hex_and_only_its_hash_is_stable() {
        let first = generate_code();
        let second = generate_code();
        assert_eq!(first.len(), LINK_CODE_BYTES * 2);
        assert!(first.chars().all(|character| character.is_ascii_hexdigit()));
        assert_ne!(first, second);
        let hash = hash_code(&first);
        assert_eq!(hash.len(), 64);
        assert_ne!(hash, first);
        assert_eq!(hash_code(&first), hash);
        assert_eq!(hash, poph_files::blob::sha256_hex(first.as_bytes()));
    }

    #[test]
    fn limiter_allows_the_burst_blocks_and_refills_over_a_minute() {
        let limiter = LinkLimiter::new(3);
        let start = Instant::now();
        for _ in 0..3 {
            assert_eq!(limiter.take_at("127.0.0.1", start), None);
        }
        let retry = limiter
            .take_at("127.0.0.1", start)
            .expect("fourth request is limited");
        assert!(retry >= 1, "{retry}");
        assert_eq!(limiter.take_at("127.0.0.2", start), None);
        let later = start + Duration::from_secs(21);
        assert_eq!(limiter.take_at("127.0.0.1", later), None);
    }

    #[test]
    fn public_url_is_built_only_with_a_configured_base() {
        let mut config = HarnessConfig::default();
        assert_eq!(public_url(&config, "code"), None);
        config.documents.public_base_url = "https://app.example.test/".to_owned();
        assert_eq!(
            public_url(&config, "code").as_deref(),
            Some("https://app.example.test/d/code")
        );
    }

    #[test]
    fn filename_never_breaks_the_disposition_header() {
        let value = disposition("proposta \"final\"\r\n.pdf");
        let text = value.to_str().expect("ASCII header");
        assert!(text.starts_with("inline; filename=\""));
        assert!(
            !text.contains('"') || text.matches('"').count() == 2,
            "{text}"
        );
        assert!(!text.contains('\n') && !text.contains('\r'), "{text}");
        let (ascii, utf8) = filename_parts("proposta caf\u{e9}.pdf");
        assert_eq!(ascii, "proposta caf_.pdf");
        assert_eq!(utf8, "proposta%20caf%C3%A9.pdf");
    }
}
