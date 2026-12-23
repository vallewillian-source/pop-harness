use std::path::Path;

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use futures::StreamExt;
use poph_files::FileConfig;
use poph_media::{MediaStore, MediaStream};
use poph_store::AttachmentRecord;
use poph_types::OrgId;

use crate::error::ApiError;
use crate::state::ServerState;

pub const HEADER_SHA: &str = "x-content-sha256";
const LIMIT_NAME: usize = 200;

pub fn read_limit(folder_blobs: &Path) -> u64 {
    FileConfig::default(folder_blobs).byte_limit
}

pub fn read_blob(folder_blobs: &Path, org: OrgId, sha256: &str) -> Result<Vec<u8>, ApiError> {
    read_blob_with_limit(folder_blobs, org, sha256, read_limit(folder_blobs))
}

pub fn read_blob_with_limit(
    folder_blobs: &Path,
    org: OrgId,
    sha256: &str,
    limit: u64,
) -> Result<Vec<u8>, ApiError> {
    poph_files::blob::read(folder_blobs, org, sha256, limit).map_err(|error| {
        tracing::warn!(org = %org, reason = %error, "file content unavailable");
        unavailable()
    })
}

fn unavailable() -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        "not_found",
        "the content of this file is not available",
    )
}

pub fn is_displayable_mime(mime: &str) -> bool {
    let base = mime
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    matches!(
        base.as_str(),
        "image/jpeg" | "image/png" | "image/webp" | "image/gif" | "application/pdf"
    ) || base.starts_with("audio/")
}

pub fn served_media(mime: &str, dangerous: bool) -> (&str, bool) {
    if dangerous || !is_displayable_mime(mime) {
        ("application/octet-stream", false)
    } else {
        (mime, true)
    }
}

pub fn parse_range(value: &str, size: u64) -> Option<(u64, u64)> {
    let spec = value.trim().strip_prefix("bytes=")?.trim();
    if spec.contains(',') || size == 0 {
        return None;
    }
    let (start_text, end_text) = spec.split_once('-')?;
    let start_text = start_text.trim();
    let end_text = end_text.trim();
    if start_text.is_empty() {
        let suffix: u64 = end_text.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = size.saturating_sub(suffix);
        return Some((start, size - 1));
    }
    let start: u64 = start_text.parse().ok()?;
    if start >= size {
        return None;
    }
    if end_text.is_empty() {
        return Some((start, size - 1));
    }
    let end: u64 = end_text.parse().ok()?;
    if start > end {
        return None;
    }
    Some((start, end.min(size - 1)))
}

fn apply_file_headers(
    response: &mut Response,
    mime: &str,
    dangerous: bool,
    name: &str,
    sha256: &str,
) {
    let (served, inline) = served_media(mime, dangerous);
    let headers = response.headers_mut();
    let mime_value = HeaderValue::from_str(served)
        .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"));
    headers.insert(header::CONTENT_TYPE, mime_value);
    headers.insert(header::CONTENT_DISPOSITION, disposition(inline, name));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; sandbox"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=0"),
    );
    if let Ok(value) = HeaderValue::from_str(&format!("\"{sha256}\"")) {
        headers.insert(header::ETAG, value);
    }
    if let Ok(value) = HeaderValue::from_str(sha256) {
        headers.insert(HEADER_SHA, value);
    }
}

pub fn response(bytes: Vec<u8>, mime: &str, name: &str, sha256: &str) -> Response {
    let size = bytes.len();
    let mut response = (StatusCode::OK, bytes).into_response();
    apply_file_headers(&mut response, mime, false, name, sha256);
    if let Ok(value) = HeaderValue::from_str(&size.to_string()) {
        response.headers_mut().insert(header::CONTENT_LENGTH, value);
    }
    response
}

fn stream_content_headers(
    headers: &mut HeaderMap,
    length: u64,
    range: Option<(u64, u64)>,
    total_size: u64,
    sha256: &str,
) {
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if let Ok(value) = HeaderValue::from_str(&length.to_string()) {
        headers.insert(header::CONTENT_LENGTH, value);
    }
    if let Some((start, end)) = range
        && let Ok(value) = HeaderValue::from_str(&format!("bytes {start}-{end}/{total_size}"))
    {
        headers.insert(header::CONTENT_RANGE, value);
    }
    if let Ok(value) = HeaderValue::from_str(&format!("\"{sha256}\"")) {
        headers.insert(header::ETAG, value);
    }
    if let Ok(value) = HeaderValue::from_str(sha256) {
        headers.insert(HEADER_SHA, value);
    }
}

pub fn stream_response(
    stream: MediaStream,
    mime: &str,
    dangerous: bool,
    name: &str,
    sha256: &str,
    range: Option<(u64, u64)>,
    total_size: u64,
) -> Response {
    let length = match range {
        Some((start, end)) => end - start + 1,
        None => total_size,
    };
    let body = Body::from_stream(
        stream
            .stream
            .map(|item| item.map_err(std::io::Error::other)),
    );
    let mut response = Response::new(body);
    *response.status_mut() = if range.is_some() {
        StatusCode::PARTIAL_CONTENT
    } else {
        StatusCode::OK
    };
    stream_content_headers(response.headers_mut(), length, range, total_size, sha256);
    apply_file_headers(&mut response, mime, dangerous, name, sha256);
    response
}

pub fn range_not_satisfiable(total_size: u64, sha256: &str) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::RANGE_NOT_SATISFIABLE;
    {
        let headers = response.headers_mut();
        headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
        if let Ok(value) = HeaderValue::from_str(&format!("bytes */{total_size}")) {
            headers.insert(header::CONTENT_RANGE, value);
        }
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from_static("0"));
        headers.insert(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        );
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'none'; sandbox"),
        );
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, max-age=0"),
        );
    }
    stream_content_headers(response.headers_mut(), 0, None, total_size, sha256);
    response
}

pub struct ServedAttachment {
    pub response: Response,
    pub size_bytes: u64,
    pub partial: bool,
}

async fn usable_size(store: &MediaStore, org: OrgId, sha: &str, limit: u64) -> Option<u64> {
    match store.size(org, sha).await {
        Ok(size) if size <= limit => Some(size),
        _ => None,
    }
}

pub async fn serve_attachment(
    state: &ServerState,
    org: OrgId,
    attachment: &AttachmentRecord,
    range_header: Option<&str>,
) -> Result<ServedAttachment, ApiError> {
    let limit = state.media_limit();
    let store = state.media();
    let local = MediaStore::disk(state.config.blobs());
    let (primary, secondary) = if attachment.stored_at.is_some() {
        (store, local)
    } else {
        (local, store)
    };
    let (source, total_size) = match usable_size(&primary, org, &attachment.sha256, limit).await {
        Some(size) => (primary, size),
        None => match usable_size(&secondary, org, &attachment.sha256, limit).await {
            Some(size) => (secondary, size),
            None => {
                tracing::warn!(
                    target: "poph_server::files",
                    org = %org,
                    attachment = %attachment.id,
                    outcome = "unavailable",
                    "attachment content is unavailable in the media store and in the local copy"
                );
                return Err(unavailable());
            }
        },
    };
    let range = match range_header {
        None => None,
        Some(value) => match parse_range(value, total_size) {
            Some(range) => Some(range),
            None => {
                return Ok(ServedAttachment {
                    response: range_not_satisfiable(total_size, &attachment.sha256),
                    size_bytes: total_size,
                    partial: false,
                });
            }
        },
    };
    let stream = match source.open_stream(org, &attachment.sha256, range).await {
        Ok(stream) => stream,
        Err(error) => {
            tracing::warn!(
                target: "poph_server::files",
                org = %org,
                attachment = %attachment.id,
                outcome = "unavailable",
                error = %error,
                "attachment content could not be opened"
            );
            return Err(unavailable());
        }
    };
    Ok(ServedAttachment {
        response: stream_response(
            stream,
            &attachment.mime,
            attachment.dangerous,
            &attachment.name,
            &attachment.sha256,
            range,
            total_size,
        ),
        size_bytes: total_size,
        partial: range.is_some(),
    })
}

fn disposition(inline: bool, name: &str) -> HeaderValue {
    let disposition_type = if inline { "inline" } else { "attachment" };
    let (ascii, utf8) = header_name(name);
    HeaderValue::from_str(&format!(
        "{disposition_type}; filename=\"{ascii}\"; filename*=UTF-8''{utf8}"
    ))
    .unwrap_or_else(|_| HeaderValue::from_static("attachment"))
}

fn header_name(name: &str) -> (String, String) {
    let cut: String = name
        .chars()
        .filter(|c| !c.is_control())
        .take(LIMIT_NAME)
        .collect();
    let ascii: String = cut
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ' | '(' | ')') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let ascii = ascii.trim().trim_matches('.').trim().to_owned();
    let ascii = if ascii.is_empty() {
        "file".to_owned()
    } else {
        ascii
    };
    let utf8 = percent_encoding(cut.trim());
    let utf8 = if utf8.is_empty() {
        "file".to_owned()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_name_with_newline_does_not_leak_into_header() {
        let (ascii, utf8) = header_name("report \"final\"\r\n.zip");
        assert!(!ascii.contains('"'), "{ascii}");
        assert!(!ascii.contains('\n') && !ascii.contains('\r'), "{ascii}");
        assert!(ascii.starts_with("report"), "{ascii}");
        assert!(!utf8.contains('"') && !utf8.contains('\n'), "{utf8}");
        let value = format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{utf8}");
        assert!(HeaderValue::from_str(&value).is_ok(), "valid header");
    }

    #[test]
    fn empty_name_becomes_file() {
        assert_eq!(header_name("").0, "file");
        assert_eq!(header_name("...").0, "file");
        let (ascii, utf8) = header_name("../../etc/passwd");
        assert!(
            !ascii.contains('/') && !utf8.contains('/'),
            "{ascii} / {utf8}"
        );
    }

    #[test]
    fn accented_name_gets_percent_encoding() {
        let (_, utf8) = header_name(&format!("technical procedure{}.pdf", '\u{e9}'));
        assert_eq!(utf8, "technical%20procedure%C3%A9.pdf");
    }

    #[test]
    fn image_pdf_and_audio_open_in_place_rest_downloads() {
        for (mime, expected) in [
            ("image/png", "inline"),
            ("application/pdf", "inline"),
            ("audio/ogg", "inline"),
            (
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
                "attachment",
            ),
            ("application/octet-stream", "attachment"),
        ] {
            let value = disposition(
                mime.starts_with("image/")
                    || mime == "application/pdf"
                    || mime.starts_with("audio/"),
                "file",
            );
            let text = value.to_str().unwrap();
            assert!(text.starts_with(expected), "{mime}: {text}");
        }
    }

    #[test]
    fn active_types_are_never_displayable() {
        for (mime, dangerous) in [
            ("text/html", false),
            ("image/svg+xml", false),
            ("application/x-msdownload", false),
            ("application/octet-stream", false),
            (
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
                false,
            ),
            ("image/png", true),
        ] {
            let (served, inline) = served_media(mime, dangerous);
            assert_eq!(served, "application/octet-stream", "{mime}");
            assert!(!inline, "{mime}");
        }
        for mime in [
            "image/jpeg",
            "image/png",
            "image/webp",
            "image/gif",
            "application/pdf",
            "audio/mpeg",
            "audio/ogg",
        ] {
            let (served, inline) = served_media(mime, false);
            assert_eq!(served, mime);
            assert!(inline, "{mime}");
        }
    }

    #[test]
    fn range_parsing_covers_partial_open_suffix_and_invalid() {
        assert_eq!(parse_range("bytes=0-0", 10), Some((0, 0)));
        assert_eq!(parse_range("bytes=2-5", 10), Some((2, 5)));
        assert_eq!(parse_range("bytes=2-", 10), Some((2, 9)));
        assert_eq!(parse_range("bytes=-3", 10), Some((7, 9)));
        assert_eq!(parse_range("bytes=-20", 10), Some((0, 9)));
        assert_eq!(parse_range("bytes=5-50", 10), Some((5, 9)));
        assert_eq!(parse_range("bytes=10-", 10), None);
        assert_eq!(parse_range("bytes=5-2", 10), None);
        assert_eq!(parse_range("bytes=0-1,3-4", 10), None);
        assert_eq!(parse_range("items=0-1", 10), None);
        assert_eq!(parse_range("bytes=-0", 10), None);
        assert_eq!(parse_range("bytes=0-0", 0), None);
    }
}
