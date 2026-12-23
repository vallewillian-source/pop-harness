use std::fmt;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::pin::Pin;
use std::time::Duration;

use futures::{Stream, StreamExt};
use poph_types::config::MediaS3Config;
use poph_types::{DomainError, Secret};
use reqwest::StatusCode;
use reqwest::redirect::Policy;
use rusty_s3::actions::{ListObjectsV2, S3Action};
use rusty_s3::{Bucket, Credentials, UrlStyle};
use thiserror::Error;
use url::Url;

pub const S3_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

const STREAM_CHUNK: usize = 64 * 1024;
const SIGNED_URL_TTL: Duration = Duration::from_secs(300);
const MAX_ERROR_BODY: u64 = 64 * 1024;
const MAX_LIST_BODY: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MediaError {
    #[error("invalid media configuration at {field}: {reason}")]
    Configuration { field: &'static str, reason: String },
    #[error("environment variable {variable} is not set or is empty")]
    MissingEnvironment { variable: String },
    #[error("invalid object key")]
    InvalidKey,
    #[error("object not found")]
    NotFound,
    #[error("object exceeds the read limit")]
    TooLarge,
    #[error("media store unavailable ({code})")]
    Unavailable { code: &'static str },
    #[error("S3 answered {status} ({code})")]
    Remote { status: u16, code: String },
    #[error("S3 response could not be read ({code})")]
    Protocol { code: &'static str },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectInfo {
    pub size: u64,
    pub content_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectSummary {
    pub key: String,
    pub size: Option<u64>,
    pub last_modified: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListPage {
    pub objects: Vec<ObjectSummary>,
    pub next_continuation: Option<String>,
}

pub struct ObjectStream {
    pub stream: Pin<Box<dyn Stream<Item = Result<Vec<u8>, MediaError>> + Send>>,
}

#[derive(Clone)]
pub struct S3Client {
    bucket: Bucket,
    credentials: Credentials,
    http: reqwest::Client,
}

impl fmt::Debug for S3Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("S3Client")
            .field("bucket", &self.bucket.name())
            .field("region", &self.bucket.region())
            .field("credentials", &"[hidden]")
            .finish_non_exhaustive()
    }
}

impl S3Client {
    pub fn new(
        config: &MediaS3Config,
        access_key: impl Into<String>,
        secret_key: Secret,
    ) -> Result<Self, MediaError> {
        let endpoint = Url::parse(&config.endpoint).map_err(|_| invalid_endpoint())?;
        if !matches!(endpoint.scheme(), "http" | "https")
            || endpoint.host_str().is_none()
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
            || endpoint.query().is_some()
            || endpoint.fragment().is_some()
            || endpoint.path() != "/"
        {
            return Err(invalid_endpoint());
        }
        let style = if config.path_style {
            UrlStyle::Path
        } else {
            UrlStyle::VirtualHost
        };
        let bucket = Bucket::new(
            endpoint,
            style,
            config.bucket.clone(),
            config.region.clone(),
        )
        .map_err(|_| MediaError::Configuration {
            field: "media.s3.bucket",
            reason: "the bucket could not be used with the endpoint and path style".to_owned(),
        })?;
        let http = reqwest::Client::builder()
            .redirect(Policy::none())
            .timeout(S3_REQUEST_TIMEOUT)
            .build()
            .map_err(|_| MediaError::Unavailable { code: "client" })?;
        let credentials = Credentials::new(access_key, secret_key.expose().clone());
        Ok(Self {
            bucket,
            credentials,
            http,
        })
    }

    pub async fn put_object(
        &self,
        key: &str,
        bytes: &[u8],
        content_type: &str,
    ) -> Result<(), MediaError> {
        if !valid_key(key) {
            return Err(MediaError::InvalidKey);
        }
        let mut action = self.bucket.put_object(Some(&self.credentials), key);
        action
            .headers_mut()
            .insert("content-type", content_type.to_owned());
        let url = action.sign(SIGNED_URL_TTL);
        let response = self
            .http
            .put(url)
            .header(reqwest::header::CONTENT_TYPE, content_type)
            .header(
                reqwest::header::CONTENT_LENGTH,
                reqwest::header::HeaderValue::from(bytes.len() as u64),
            )
            .body(bytes.to_vec())
            .send()
            .await
            .map_err(transport_error)?;
        if response.status().is_success() {
            return Ok(());
        }
        let status = response.status().as_u16();
        Err(status_error(status, response).await)
    }

    pub async fn put_object_file(
        &self,
        key: &str,
        path: &Path,
        size: u64,
        content_type: &str,
    ) -> Result<(), MediaError> {
        if !valid_key(key) {
            return Err(MediaError::InvalidKey);
        }
        let mut action = self.bucket.put_object(Some(&self.credentials), key);
        action
            .headers_mut()
            .insert("content-type", content_type.to_owned());
        let url = action.sign(SIGNED_URL_TTL);
        let file = File::open(path).map_err(|_| MediaError::Unavailable { code: "local_open" })?;
        let body = file_stream(file, size);
        let response = self
            .http
            .put(url)
            .header(reqwest::header::CONTENT_TYPE, content_type)
            .header(
                reqwest::header::CONTENT_LENGTH,
                reqwest::header::HeaderValue::from(size),
            )
            .body(reqwest::Body::wrap_stream(body))
            .send()
            .await
            .map_err(transport_error)?;
        if response.status().is_success() {
            return Ok(());
        }
        let status = response.status().as_u16();
        Err(status_error(status, response).await)
    }

    pub async fn get_object_stream(
        &self,
        key: &str,
        range: Option<(u64, u64)>,
    ) -> Result<ObjectStream, MediaError> {
        if !valid_key(key) {
            return Err(MediaError::InvalidKey);
        }
        let action = self.bucket.get_object(Some(&self.credentials), key);
        let url = action.sign(SIGNED_URL_TTL);
        let mut request = self.http.get(url);
        if let Some((start, end)) = range {
            request = request.header(reqwest::header::RANGE, format!("bytes={start}-{end}"));
        }
        let response = request.send().await.map_err(transport_error)?;
        let status = response.status();
        if status == StatusCode::NOT_FOUND {
            return Err(MediaError::NotFound);
        }
        if status == StatusCode::RANGE_NOT_SATISFIABLE {
            return Err(MediaError::Remote {
                status: 416,
                code: "RangeNotSatisfiable".to_owned(),
            });
        }
        if range.is_some() {
            if status != StatusCode::PARTIAL_CONTENT {
                if status.is_success() {
                    return Err(MediaError::Protocol {
                        code: "range_not_honored",
                    });
                }
                return Err(status_error(status.as_u16(), response).await);
            }
        } else if !status.is_success() {
            return Err(status_error(status.as_u16(), response).await);
        }
        let stream = response.bytes_stream().map(|item| {
            item.map(|bytes| bytes.to_vec()).map_err(|error| {
                if error.is_timeout() {
                    MediaError::Unavailable { code: "timeout" }
                } else {
                    MediaError::Unavailable { code: "body" }
                }
            })
        });
        Ok(ObjectStream {
            stream: Box::pin(stream),
        })
    }

    pub async fn get_object(&self, key: &str, limit: u64) -> Result<Vec<u8>, MediaError> {
        if !valid_key(key) {
            return Err(MediaError::InvalidKey);
        }
        let action = self.bucket.get_object(Some(&self.credentials), key);
        let url = action.sign(SIGNED_URL_TTL);
        let response = self.http.get(url).send().await.map_err(transport_error)?;
        let status = response.status();
        if status == StatusCode::NOT_FOUND {
            return Err(MediaError::NotFound);
        }
        if !status.is_success() {
            return Err(status_error(status.as_u16(), response).await);
        }
        read_body(response, limit).await
    }

    pub async fn head_object(&self, key: &str) -> Result<ObjectInfo, MediaError> {
        if !valid_key(key) {
            return Err(MediaError::InvalidKey);
        }
        let action = self.bucket.head_object(Some(&self.credentials), key);
        let url = action.sign(SIGNED_URL_TTL);
        let response = self.http.head(url).send().await.map_err(transport_error)?;
        let status = response.status();
        if status == StatusCode::NOT_FOUND {
            return Err(MediaError::NotFound);
        }
        if !status.is_success() {
            return Err(status_error(status.as_u16(), response).await);
        }
        let size = response
            .headers()
            .get(reqwest::header::CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0);
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        Ok(ObjectInfo { size, content_type })
    }

    pub async fn head_bucket(&self) -> Result<(), MediaError> {
        let action = self.bucket.head_bucket(Some(&self.credentials));
        let url = action.sign(SIGNED_URL_TTL);
        let response = self.http.head(url).send().await.map_err(transport_error)?;
        if response.status().is_success() {
            return Ok(());
        }
        let status = response.status().as_u16();
        Err(status_error(status, response).await)
    }

    pub async fn delete_object(&self, key: &str) -> Result<(), MediaError> {
        if !valid_key(key) {
            return Err(MediaError::InvalidKey);
        }
        let action = self.bucket.delete_object(Some(&self.credentials), key);
        let url = action.sign(SIGNED_URL_TTL);
        let response = self
            .http
            .delete(url)
            .send()
            .await
            .map_err(transport_error)?;
        let status = response.status();
        if status == StatusCode::NOT_FOUND {
            return Err(MediaError::NotFound);
        }
        if status.is_success() {
            return Ok(());
        }
        Err(status_error(status.as_u16(), response).await)
    }

    pub async fn list_objects(
        &self,
        prefix: &str,
        continuation: Option<&str>,
    ) -> Result<ListPage, MediaError> {
        let mut action = self.bucket.list_objects_v2(Some(&self.credentials));
        if !prefix.is_empty() {
            action.with_prefix(prefix.to_owned());
        }
        if let Some(token) = continuation.filter(|token| !token.is_empty()) {
            action.with_continuation_token(token.to_owned());
        }
        let url = action.sign(SIGNED_URL_TTL);
        let response = self.http.get(url).send().await.map_err(transport_error)?;
        let status = response.status();
        if !status.is_success() {
            return Err(status_error(status.as_u16(), response).await);
        }
        let body = read_body(response, MAX_LIST_BODY).await?;
        let text = String::from_utf8(body).map_err(|_| MediaError::Protocol {
            code: "list_encoding",
        })?;
        let parsed = ListObjectsV2::parse_response(&text).map_err(|_| MediaError::Protocol {
            code: "list_response",
        })?;
        let objects = parsed
            .contents
            .into_iter()
            .map(|item| ObjectSummary {
                key: item.key,
                size: item.size,
                last_modified: item.last_modified,
            })
            .collect();
        Ok(ListPage {
            objects,
            next_continuation: parsed.next_continuation_token,
        })
    }

    #[cfg(test)]
    fn signed_get_url_with_time(&self, key: &str, expires: Duration, at: &jiff::Timestamp) -> Url {
        self.bucket
            .get_object(Some(&self.credentials), key)
            .sign_with_time(expires, at)
    }
}

fn file_stream(
    file: File,
    size: u64,
) -> impl Stream<Item = Result<Vec<u8>, std::io::Error>> + Send {
    futures::stream::unfold((file, size), |(mut file, remaining)| async move {
        if remaining == 0 {
            return None;
        }
        let want = remaining.min(STREAM_CHUNK as u64) as usize;
        let mut buffer = vec![0u8; want];
        match file.read(&mut buffer) {
            Ok(0) => None,
            Ok(read) => {
                buffer.truncate(read);
                Some((Ok(buffer), (file, remaining - read as u64)))
            }
            Err(error) => Some((Err(error), (file, 0))),
        }
    })
}

fn invalid_endpoint() -> MediaError {
    MediaError::Configuration {
        field: "media.s3.endpoint",
        reason: "use an http(s) base URL without path, query or userinfo".to_owned(),
    }
}

fn transport_error(error: reqwest::Error) -> MediaError {
    let code = if error.is_timeout() {
        "timeout"
    } else if error.is_connect() {
        "connect"
    } else {
        "request"
    };
    MediaError::Unavailable { code }
}

async fn read_body(response: reqwest::Response, limit: u64) -> Result<Vec<u8>, MediaError> {
    if let Some(length) = response.content_length()
        && length > limit
    {
        return Err(MediaError::TooLarge);
    }
    let mut body = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|error| MediaError::Unavailable {
            code: if error.is_timeout() {
                "timeout"
            } else {
                "body"
            },
        })?;
        if (body.len() as u64).saturating_add(chunk.len() as u64) > limit {
            return Err(MediaError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

async fn status_error(status: u16, response: reqwest::Response) -> MediaError {
    let body = read_body(response, MAX_ERROR_BODY)
        .await
        .unwrap_or_default();
    let code = xml_code(&body).unwrap_or_else(|| status_code(status));
    MediaError::Remote { status, code }
}

fn xml_code(body: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(body);
    let start = text.find("<Code>")? + "<Code>".len();
    let rest = &text[start..];
    let end = rest.find("</Code>")?;
    let sanitized: String = rest[..end]
        .trim()
        .chars()
        .filter(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.')
        })
        .take(64)
        .collect();
    (!sanitized.is_empty()).then_some(sanitized)
}

fn status_code(status: u16) -> String {
    match status {
        400 => "BadRequest",
        401 => "Unauthorized",
        403 => "AccessDenied",
        404 => "NotFound",
        405 => "MethodNotAllowed",
        409 => "Conflict",
        500 => "InternalError",
        503 => "ServiceUnavailable",
        _ => "HttpError",
    }
    .to_owned()
}

fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && !key.starts_with('/')
        && !key.ends_with('/')
        && !key.contains("//")
        && !key
            .chars()
            .any(|character| character.is_control() || character == '\\')
        && key
            .split('/')
            .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
}

pub(crate) fn map_configuration_error(error: DomainError) -> MediaError {
    match error {
        DomainError::Validation { field, reason } => MediaError::Configuration { field, reason },
        other => MediaError::Configuration {
            field: "media",
            reason: other.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AWS_ACCESS_KEY: &str = "AKIAIOSFODNN7EXAMPLE";
    const AWS_SECRET_KEY: &str = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";

    fn aws_bucket(path_style: bool) -> MediaS3Config {
        MediaS3Config {
            endpoint: "https://s3.amazonaws.com".to_owned(),
            region: "us-east-1".to_owned(),
            bucket: "examplebucket".to_owned(),
            path_style,
            ..MediaS3Config::default()
        }
    }

    #[test]
    fn signer_matches_the_aws_sigv4_presigned_vector() {
        let client = S3Client::new(
            &aws_bucket(false),
            AWS_ACCESS_KEY,
            Secret::new(AWS_SECRET_KEY.to_owned()),
        )
        .expect("client");
        let at = jiff::Timestamp::from_second(1_369_353_600).expect("timestamp");
        let url = client.signed_get_url_with_time("test.txt", Duration::from_secs(86_400), &at);
        let expected = "https://examplebucket.s3.amazonaws.com/test.txt?X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential=AKIAIOSFODNN7EXAMPLE%2F20130524%2Fus-east-1%2Fs3%2Faws4_request&X-Amz-Date=20130524T000000Z&X-Amz-Expires=86400&X-Amz-SignedHeaders=host&X-Amz-Signature=aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404";
        assert_eq!(url.as_str(), expected);
    }

    #[test]
    fn path_style_url_keeps_the_bucket_in_the_path() {
        let config = MediaS3Config {
            endpoint: "http://127.0.0.1:9000".to_owned(),
            region: "us-east-1".to_owned(),
            bucket: "pop-harness-media-test".to_owned(),
            path_style: true,
            ..MediaS3Config::default()
        };
        let client = S3Client::new(&config, "test-key", Secret::new("test-secret".to_owned()))
            .expect("client");
        let at = jiff::Timestamp::from_second(1_700_000_000).expect("timestamp");
        let url = client.signed_get_url_with_time(
            "orgs/org/attachments/file",
            Duration::from_secs(60),
            &at,
        );
        assert!(
            url.as_str().starts_with(
                "http://127.0.0.1:9000/pop-harness-media-test/orgs/org/attachments/file?"
            ),
            "{url}"
        );
    }

    #[test]
    fn endpoint_validation_rejects_paths_and_userinfo() {
        for endpoint in [
            "",
            "127.0.0.1:9000",
            "ftp://127.0.0.1:9000",
            "http://127.0.0.1:9000/base",
            "http://user:pass@127.0.0.1:9000",
            "http://127.0.0.1:9000?query=1",
            "http://127.0.0.1:9000#fragment",
        ] {
            let mut config = aws_bucket(true);
            config.endpoint = endpoint.to_owned();
            let error = S3Client::new(&config, "key", Secret::new("secret".to_owned()))
                .expect_err("invalid endpoint");
            assert!(
                matches!(
                    error,
                    MediaError::Configuration {
                        field: "media.s3.endpoint",
                        ..
                    }
                ),
                "{endpoint}: {error:?}"
            );
            assert!(!error.to_string().contains("secret"), "{endpoint}: {error}");
        }
    }

    #[test]
    fn debug_redacts_credentials() {
        let secret = "super-secret-value-9f8e7d";
        let access = "access-key-id-123456";
        let client = S3Client::new(&aws_bucket(true), access, Secret::new(secret.to_owned()))
            .expect("client");
        let text = format!("{client:?}");
        assert!(!text.contains(secret), "{text}");
        assert!(!text.contains(access), "{text}");
        assert!(text.contains("[hidden]"), "{text}");
    }

    #[test]
    fn keys_with_dot_segments_or_empty_parts_are_refused() {
        for key in ["", "/a", "a/", "a//b", "a/../b", "./a", "a\\b"] {
            assert!(!valid_key(key), "{key:?}");
        }
        let valid = format!("orgs/org/attachments/{}", "a".repeat(64));
        assert!(valid_key(&valid));
        assert!(valid_key("prefix/orgs/org/attachments/file.png"));
    }

    #[test]
    fn error_codes_are_sanitized_and_never_carry_secrets() {
        let secret = "top-secret-credential-xyz";
        let error = MediaError::Remote {
            status: 403,
            code: xml_code(
                format!(
                    "<Error><Code>SignatureDoesNotMatch</Code><Message>{secret}</Message></Error>"
                )
                .as_bytes(),
            )
            .expect("code"),
        };
        assert_eq!(error.to_string(), "S3 answered 403 (SignatureDoesNotMatch)");
        assert!(!error.to_string().contains(secret));
        assert_eq!(xml_code(b"<Error><Code></Code></Error>"), None);
    }

    #[test]
    fn configuration_errors_are_mapped_without_losing_the_field() {
        let error = map_configuration_error(DomainError::Validation {
            field: "media.max_file_bytes",
            reason: "outside the range 1 to 104857600".to_owned(),
        });
        assert_eq!(
            error.to_string(),
            "invalid media configuration at media.max_file_bytes: outside the range 1 to 104857600"
        );
    }
}
