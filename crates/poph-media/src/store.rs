use std::fmt;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use futures::Stream;

use poph_types::config::{MediaBackend, MediaConfig, MediaS3Config};
use poph_types::metrics::{MediaMetrics, MediaOutcome, MediaStoreOperation};
use poph_types::{OrgId, Secret};

use crate::s3::{ListPage, MediaError, ObjectSummary, S3Client, map_configuration_error};

const STREAM_CHUNK: usize = 64 * 1024;

pub struct MediaStream {
    pub stream: Pin<Box<dyn Stream<Item = Result<Vec<u8>, MediaError>> + Send>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredObject {
    pub key: String,
    pub hash: String,
    pub size: Option<u64>,
    pub last_modified: Option<String>,
}

#[derive(Clone)]
pub struct MediaStore {
    inner: MediaStoreInner,
}

#[derive(Clone)]
enum MediaStoreInner {
    Disk {
        blob_folder: PathBuf,
        metrics: Option<MediaMetrics>,
    },
    S3 {
        client: Arc<S3Client>,
        prefix: String,
        available: Arc<AtomicBool>,
        metrics: Option<MediaMetrics>,
    },
}

impl fmt::Debug for MediaStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.inner {
            MediaStoreInner::Disk { blob_folder, .. } => f
                .debug_struct("MediaStore::Disk")
                .field("blob_folder", blob_folder)
                .finish(),
            MediaStoreInner::S3 {
                client,
                prefix,
                available,
                ..
            } => f
                .debug_struct("MediaStore::S3")
                .field("client", client)
                .field("prefix", prefix)
                .field("available", &available.load(Ordering::Relaxed))
                .finish(),
        }
    }
}

impl MediaStore {
    pub fn disk(blob_folder: impl Into<PathBuf>) -> Self {
        Self {
            inner: MediaStoreInner::Disk {
                blob_folder: blob_folder.into(),
                metrics: None,
            },
        }
    }

    pub fn s3(
        config: &MediaS3Config,
        access_key: impl Into<String>,
        secret_key: Secret,
        metrics: Option<MediaMetrics>,
    ) -> Result<Self, MediaError> {
        let client = S3Client::new(config, access_key, secret_key)?;
        Ok(Self {
            inner: MediaStoreInner::S3 {
                client: Arc::new(client),
                prefix: config.prefix.clone(),
                available: Arc::new(AtomicBool::new(false)),
                metrics,
            },
        })
    }

    pub fn from_config<F>(
        config: &MediaConfig,
        blob_folder: impl Into<PathBuf>,
        lookup: F,
        metrics: Option<MediaMetrics>,
    ) -> Result<Self, MediaError>
    where
        F: Fn(&str) -> Option<String>,
    {
        config.validate().map_err(map_configuration_error)?;
        let blob_folder = blob_folder.into();
        match config.backend {
            MediaBackend::Disk => Ok(Self {
                inner: MediaStoreInner::Disk {
                    blob_folder,
                    metrics,
                },
            }),
            MediaBackend::S3 => {
                let s3 = config
                    .s3
                    .as_ref()
                    .ok_or_else(|| MediaError::Configuration {
                        field: "media.s3",
                        reason: "required when media.backend is \"s3\"".to_owned(),
                    })?;
                let access_key = required_variable(&lookup, &s3.access_key_env)?;
                let secret_key = required_variable(&lookup, &s3.secret_key_env)?;
                Self::s3(s3, access_key, Secret::new(secret_key), metrics)
            }
        }
    }

    pub fn is_disk(&self) -> bool {
        matches!(self.inner, MediaStoreInner::Disk { .. })
    }

    pub fn is_s3(&self) -> bool {
        matches!(self.inner, MediaStoreInner::S3 { .. })
    }

    pub fn available(&self) -> bool {
        match &self.inner {
            MediaStoreInner::Disk { .. } => true,
            MediaStoreInner::S3 { available, .. } => available.load(Ordering::Relaxed),
        }
    }

    pub fn key(&self, org: OrgId, sha: &str) -> String {
        match &self.inner {
            MediaStoreInner::Disk { .. } => object_key("", org, sha),
            MediaStoreInner::S3 { prefix, .. } => object_key(prefix, org, sha),
        }
    }

    pub fn agent_avatar_key(&self, org: OrgId, sha: &str) -> String {
        match &self.inner {
            MediaStoreInner::Disk { .. } => agent_avatar_key("", org, sha),
            MediaStoreInner::S3 { prefix, .. } => agent_avatar_key(prefix, org, sha),
        }
    }

    pub async fn refresh_availability(&self) -> Result<(), MediaError> {
        let result = match &self.inner {
            MediaStoreInner::Disk { .. } => Ok(()),
            MediaStoreInner::S3 { client, .. } => client.head_bucket().await,
        };
        self.finish(MediaStoreOperation::HeadBucket, &result);
        result
    }

    pub async fn put(
        &self,
        org: OrgId,
        sha: &str,
        mime: &str,
        bytes: &[u8],
    ) -> Result<(), MediaError> {
        let result = self.put_inner(org, sha, mime, bytes).await;
        self.finish(MediaStoreOperation::Put, &result);
        result
    }

    async fn put_inner(
        &self,
        org: OrgId,
        sha: &str,
        mime: &str,
        bytes: &[u8],
    ) -> Result<(), MediaError> {
        validate_sha(sha)?;
        match &self.inner {
            MediaStoreInner::Disk { .. } => Ok(()),
            MediaStoreInner::S3 { client, prefix, .. } => {
                let content_type = if mime.trim().is_empty() {
                    "application/octet-stream"
                } else {
                    mime
                };
                client
                    .put_object(&object_key(prefix, org, sha), bytes, content_type)
                    .await
            }
        }
    }

    pub async fn get(&self, org: OrgId, sha: &str, limit: u64) -> Result<Vec<u8>, MediaError> {
        let result = self.get_inner(org, sha, limit).await;
        self.finish(MediaStoreOperation::Get, &result);
        result
    }

    async fn get_inner(&self, org: OrgId, sha: &str, limit: u64) -> Result<Vec<u8>, MediaError> {
        validate_sha(sha)?;
        match &self.inner {
            MediaStoreInner::Disk { blob_folder, .. } => read_local(blob_folder, org, sha, limit),
            MediaStoreInner::S3 { client, prefix, .. } => {
                client
                    .get_object(&object_key(prefix, org, sha), limit)
                    .await
            }
        }
    }

    pub async fn size(&self, org: OrgId, sha: &str) -> Result<u64, MediaError> {
        let result = self.size_inner(org, sha).await;
        self.finish(MediaStoreOperation::HeadObject, &result);
        result
    }

    async fn size_inner(&self, org: OrgId, sha: &str) -> Result<u64, MediaError> {
        validate_sha(sha)?;
        match &self.inner {
            MediaStoreInner::Disk { blob_folder, .. } => {
                let path = local_path(blob_folder, org, sha);
                let metadata = fs::metadata(&path).map_err(|_| MediaError::NotFound)?;
                if !metadata.is_file() {
                    return Err(MediaError::NotFound);
                }
                Ok(metadata.len())
            }
            MediaStoreInner::S3 { client, prefix, .. } => {
                let info = client.head_object(&object_key(prefix, org, sha)).await?;
                Ok(info.size)
            }
        }
    }

    pub async fn open_stream(
        &self,
        org: OrgId,
        sha: &str,
        range: Option<(u64, u64)>,
    ) -> Result<MediaStream, MediaError> {
        let result = self.open_stream_inner(org, sha, range).await;
        self.finish(MediaStoreOperation::Get, &result);
        result
    }

    async fn open_stream_inner(
        &self,
        org: OrgId,
        sha: &str,
        range: Option<(u64, u64)>,
    ) -> Result<MediaStream, MediaError> {
        validate_sha(sha)?;
        match &self.inner {
            MediaStoreInner::Disk { blob_folder, .. } => {
                open_local_stream(blob_folder, org, sha, range)
            }
            MediaStoreInner::S3 { client, prefix, .. } => {
                let object = client
                    .get_object_stream(&object_key(prefix, org, sha), range)
                    .await?;
                Ok(MediaStream {
                    stream: object.stream,
                })
            }
        }
    }

    pub async fn put_file(
        &self,
        org: OrgId,
        sha: &str,
        mime: &str,
        path: &Path,
        size: u64,
    ) -> Result<(), MediaError> {
        let result = self.put_file_inner(org, sha, mime, path, size).await;
        self.finish(MediaStoreOperation::Put, &result);
        result
    }

    async fn put_file_inner(
        &self,
        org: OrgId,
        sha: &str,
        mime: &str,
        path: &Path,
        size: u64,
    ) -> Result<(), MediaError> {
        validate_sha(sha)?;
        match &self.inner {
            MediaStoreInner::Disk { .. } => Ok(()),
            MediaStoreInner::S3 { client, prefix, .. } => {
                let content_type = if mime.trim().is_empty() {
                    "application/octet-stream"
                } else {
                    mime
                };
                client
                    .put_object_file(&object_key(prefix, org, sha), path, size, content_type)
                    .await
            }
        }
    }

    pub async fn exists(&self, org: OrgId, sha: &str) -> Result<bool, MediaError> {
        let result = self.exists_inner(org, sha).await;
        self.finish(MediaStoreOperation::HeadObject, &result);
        result
    }

    async fn exists_inner(&self, org: OrgId, sha: &str) -> Result<bool, MediaError> {
        validate_sha(sha)?;
        match &self.inner {
            MediaStoreInner::Disk { blob_folder, .. } => {
                Ok(local_path(blob_folder, org, sha).is_file())
            }
            MediaStoreInner::S3 { client, prefix, .. } => {
                match client.head_object(&object_key(prefix, org, sha)).await {
                    Ok(_) => Ok(true),
                    Err(MediaError::NotFound) => Ok(false),
                    Err(error) => Err(error),
                }
            }
        }
    }

    pub async fn delete(&self, org: OrgId, sha: &str) -> Result<(), MediaError> {
        let result = self.delete_inner(org, sha).await;
        self.finish(MediaStoreOperation::Delete, &result);
        result
    }

    async fn delete_inner(&self, org: OrgId, sha: &str) -> Result<(), MediaError> {
        validate_sha(sha)?;
        match &self.inner {
            MediaStoreInner::Disk { .. } => Ok(()),
            MediaStoreInner::S3 { client, prefix, .. } => {
                match client.delete_object(&object_key(prefix, org, sha)).await {
                    Ok(()) | Err(MediaError::NotFound) => Ok(()),
                    Err(error) => Err(error),
                }
            }
        }
    }

    pub async fn list(&self, org: OrgId) -> Result<Vec<StoredObject>, MediaError> {
        let result = self.list_inner(org).await;
        self.finish(MediaStoreOperation::List, &result);
        result
    }

    async fn list_inner(&self, org: OrgId) -> Result<Vec<StoredObject>, MediaError> {
        match &self.inner {
            MediaStoreInner::Disk { .. } => Ok(Vec::new()),
            MediaStoreInner::S3 { client, prefix, .. } => {
                let base = format!("{prefix}orgs/{org}/attachments/");
                list_s3_prefix(client, &base).await
            }
        }
    }

    pub async fn put_agent_avatar(
        &self,
        org: OrgId,
        sha: &str,
        mime: &str,
        bytes: &[u8],
    ) -> Result<(), MediaError> {
        let result = self.put_agent_avatar_inner(org, sha, mime, bytes).await;
        self.finish(MediaStoreOperation::Put, &result);
        result
    }

    async fn put_agent_avatar_inner(
        &self,
        org: OrgId,
        sha: &str,
        mime: &str,
        bytes: &[u8],
    ) -> Result<(), MediaError> {
        validate_sha(sha)?;
        match &self.inner {
            MediaStoreInner::Disk { blob_folder, .. } => {
                write_avatar_local(blob_folder, org, sha, bytes)
            }
            MediaStoreInner::S3 { client, prefix, .. } => {
                let content_type = if mime.trim().is_empty() {
                    "application/octet-stream"
                } else {
                    mime
                };
                client
                    .put_object(&agent_avatar_key(prefix, org, sha), bytes, content_type)
                    .await
            }
        }
    }

    pub async fn get_agent_avatar(
        &self,
        org: OrgId,
        sha: &str,
        limit: u64,
    ) -> Result<Vec<u8>, MediaError> {
        let result = self.get_agent_avatar_inner(org, sha, limit).await;
        self.finish(MediaStoreOperation::Get, &result);
        result
    }

    async fn get_agent_avatar_inner(
        &self,
        org: OrgId,
        sha: &str,
        limit: u64,
    ) -> Result<Vec<u8>, MediaError> {
        validate_sha(sha)?;
        match &self.inner {
            MediaStoreInner::Disk { blob_folder, .. } => {
                read_avatar_local(blob_folder, org, sha, limit)
            }
            MediaStoreInner::S3 { client, prefix, .. } => {
                client
                    .get_object(&agent_avatar_key(prefix, org, sha), limit)
                    .await
            }
        }
    }

    pub async fn exists_agent_avatar(&self, org: OrgId, sha: &str) -> Result<bool, MediaError> {
        let result = self.exists_agent_avatar_inner(org, sha).await;
        self.finish(MediaStoreOperation::HeadObject, &result);
        result
    }

    async fn exists_agent_avatar_inner(&self, org: OrgId, sha: &str) -> Result<bool, MediaError> {
        validate_sha(sha)?;
        match &self.inner {
            MediaStoreInner::Disk { blob_folder, .. } => {
                Ok(avatar_path(blob_folder, org, sha).is_file())
            }
            MediaStoreInner::S3 { client, prefix, .. } => {
                match client
                    .head_object(&agent_avatar_key(prefix, org, sha))
                    .await
                {
                    Ok(_) => Ok(true),
                    Err(MediaError::NotFound) => Ok(false),
                    Err(error) => Err(error),
                }
            }
        }
    }

    pub async fn delete_agent_avatar(&self, org: OrgId, sha: &str) -> Result<(), MediaError> {
        let result = self.delete_agent_avatar_inner(org, sha).await;
        self.finish(MediaStoreOperation::Delete, &result);
        result
    }

    async fn delete_agent_avatar_inner(&self, org: OrgId, sha: &str) -> Result<(), MediaError> {
        validate_sha(sha)?;
        match &self.inner {
            MediaStoreInner::Disk { blob_folder, .. } => delete_avatar_local(blob_folder, org, sha),
            MediaStoreInner::S3 { client, prefix, .. } => {
                match client
                    .delete_object(&agent_avatar_key(prefix, org, sha))
                    .await
                {
                    Ok(()) | Err(MediaError::NotFound) => Ok(()),
                    Err(error) => Err(error),
                }
            }
        }
    }

    pub async fn list_agent_avatars(&self, org: OrgId) -> Result<Vec<StoredObject>, MediaError> {
        let result = self.list_agent_avatars_inner(org).await;
        self.finish(MediaStoreOperation::List, &result);
        result
    }

    async fn list_agent_avatars_inner(&self, org: OrgId) -> Result<Vec<StoredObject>, MediaError> {
        match &self.inner {
            MediaStoreInner::Disk { blob_folder, .. } => list_avatar_local(blob_folder, org),
            MediaStoreInner::S3 { client, prefix, .. } => {
                let base = format!("{prefix}orgs/{org}/agent-avatars/");
                list_s3_prefix(client, &base).await
            }
        }
    }

    fn metrics(&self) -> Option<&MediaMetrics> {
        match &self.inner {
            MediaStoreInner::Disk { metrics, .. } | MediaStoreInner::S3 { metrics, .. } => {
                metrics.as_ref()
            }
        }
    }

    fn finish<T>(&self, operation: MediaStoreOperation, result: &Result<T, MediaError>) {
        let outcome = if result.is_ok() {
            MediaOutcome::Ok
        } else {
            MediaOutcome::Error
        };
        if let Some(metrics) = self.metrics() {
            metrics.store_op(operation, outcome);
        }
        if let MediaStoreInner::S3 { available, .. } = &self.inner {
            match result {
                Ok(_) => available.store(true, Ordering::Relaxed),
                Err(MediaError::Unavailable { .. } | MediaError::Remote { .. }) => {
                    available.store(false, Ordering::Relaxed);
                }
                Err(_) => {}
            }
        }
    }
}

pub fn object_key(prefix: &str, org: OrgId, sha: &str) -> String {
    format!("{prefix}orgs/{org}/attachments/{sha}")
}

pub fn agent_avatar_key(prefix: &str, org: OrgId, sha: &str) -> String {
    format!("{prefix}orgs/{org}/agent-avatars/{sha}")
}

async fn list_s3_prefix(client: &S3Client, base: &str) -> Result<Vec<StoredObject>, MediaError> {
    let mut continuation: Option<String> = None;
    let mut objects = Vec::new();
    loop {
        let ListPage {
            objects: page,
            next_continuation,
        } = client.list_objects(base, continuation.as_deref()).await?;
        for ObjectSummary {
            key,
            size,
            last_modified,
        } in page
        {
            let hash = key.strip_prefix(base).unwrap_or(key.as_str()).to_owned();
            objects.push(StoredObject {
                key,
                hash,
                size,
                last_modified,
            });
        }
        match next_continuation {
            Some(token) if !token.is_empty() => continuation = Some(token),
            _ => break,
        }
    }
    Ok(objects)
}

fn required_variable<F>(lookup: &F, variable: &str) -> Result<String, MediaError>
where
    F: Fn(&str) -> Option<String>,
{
    lookup(variable)
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| MediaError::MissingEnvironment {
            variable: variable.to_owned(),
        })
}

fn validate_sha(sha: &str) -> Result<(), MediaError> {
    if sha.len() == 64
        && sha
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        Ok(())
    } else {
        Err(MediaError::InvalidKey)
    }
}

fn local_path(blob_folder: &Path, org: OrgId, sha: &str) -> PathBuf {
    blob_folder.join(org.to_string()).join(sha)
}

fn open_local_stream(
    blob_folder: &Path,
    org: OrgId,
    sha: &str,
    range: Option<(u64, u64)>,
) -> Result<MediaStream, MediaError> {
    let path = local_path(blob_folder, org, sha);
    let metadata = fs::metadata(&path).map_err(|_| MediaError::NotFound)?;
    if !metadata.is_file() {
        return Err(MediaError::NotFound);
    }
    let total = metadata.len();
    let (start, length) = match range {
        None => (0u64, total),
        Some((start, end)) => {
            if total == 0 || start > end || end >= total {
                return Err(MediaError::Protocol {
                    code: "invalid_range",
                });
            }
            (start, end - start + 1)
        }
    };
    let mut file = File::open(&path).map_err(|_| MediaError::Unavailable { code: "local_open" })?;
    if start > 0 {
        file.seek(SeekFrom::Start(start))
            .map_err(|_| MediaError::Unavailable { code: "local_seek" })?;
    }
    let stream = futures::stream::unfold((file, length), |(mut file, remaining)| async move {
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
            Err(_) => Some((
                Err(MediaError::Unavailable { code: "local_read" }),
                (file, 0),
            )),
        }
    });
    Ok(MediaStream {
        stream: Box::pin(stream),
    })
}

fn read_local(
    blob_folder: &Path,
    org: OrgId,
    sha: &str,
    limit: u64,
) -> Result<Vec<u8>, MediaError> {
    let path = local_path(blob_folder, org, sha);
    let metadata = fs::metadata(&path).map_err(|_| MediaError::NotFound)?;
    if !metadata.is_file() {
        return Err(MediaError::NotFound);
    }
    if metadata.len() > limit {
        return Err(MediaError::TooLarge);
    }
    fs::read(&path).map_err(|_| MediaError::Unavailable { code: "local_read" })
}

fn avatar_dir(blob_folder: &Path, org: OrgId) -> PathBuf {
    blob_folder.join("agent-avatars").join(org.to_string())
}

fn avatar_path(blob_folder: &Path, org: OrgId, sha: &str) -> PathBuf {
    avatar_dir(blob_folder, org).join(sha)
}

static AVATAR_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn write_avatar_local(
    blob_folder: &Path,
    org: OrgId,
    sha: &str,
    bytes: &[u8],
) -> Result<(), MediaError> {
    let dir = avatar_dir(blob_folder, org);
    ensure_avatar_dir(&dir)?;
    let destination = dir.join(sha);
    let sequence = AVATAR_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temporary = dir.join(format!(".{sha}.{}.{sequence}.tmp", std::process::id()));
    let result = write_avatar_temp(&temporary, &destination, bytes);
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(|_| MediaError::Unavailable {
        code: "local_write",
    })
}

fn write_avatar_temp(temporary: &Path, destination: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(temporary, fs::Permissions::from_mode(0o600))?;
    }
    fs::rename(temporary, destination)
}

#[cfg(unix)]
fn ensure_avatar_dir(path: &Path) -> Result<(), MediaError> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

    let mut builder = fs::DirBuilder::new();
    builder.recursive(true).mode(0o700);
    builder.create(path).map_err(|_| MediaError::Unavailable {
        code: "local_write",
    })?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(|_| {
        MediaError::Unavailable {
            code: "local_write",
        }
    })
}

#[cfg(not(unix))]
fn ensure_avatar_dir(path: &Path) -> Result<(), MediaError> {
    fs::create_dir_all(path).map_err(|_| MediaError::Unavailable {
        code: "local_write",
    })
}

fn read_avatar_local(
    blob_folder: &Path,
    org: OrgId,
    sha: &str,
    limit: u64,
) -> Result<Vec<u8>, MediaError> {
    let path = avatar_path(blob_folder, org, sha);
    let metadata = fs::metadata(&path).map_err(|_| MediaError::NotFound)?;
    if !metadata.is_file() {
        return Err(MediaError::NotFound);
    }
    if metadata.len() > limit {
        return Err(MediaError::TooLarge);
    }
    fs::read(&path).map_err(|_| MediaError::Unavailable { code: "local_read" })
}

fn delete_avatar_local(blob_folder: &Path, org: OrgId, sha: &str) -> Result<(), MediaError> {
    match fs::remove_file(avatar_path(blob_folder, org, sha)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(MediaError::Unavailable {
            code: "local_delete",
        }),
    }
}

fn list_avatar_local(blob_folder: &Path, org: OrgId) -> Result<Vec<StoredObject>, MediaError> {
    let dir = avatar_dir(blob_folder, org);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Vec::new());
        }
        Err(_) => {
            return Err(MediaError::Unavailable { code: "local_read" });
        }
    };
    let mut objects = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|_| MediaError::Unavailable { code: "local_read" })?;
        let name = entry.file_name();
        let Some(hash) = name
            .to_str()
            .filter(|candidate| validate_sha(candidate).is_ok())
        else {
            continue;
        };
        let metadata = entry
            .metadata()
            .map_err(|_| MediaError::Unavailable { code: "local_read" })?;
        if !metadata.is_file() {
            continue;
        }
        objects.push(StoredObject {
            key: agent_avatar_key("", org, hash),
            hash: hash.to_owned(),
            size: Some(metadata.len()),
            last_modified: None,
        });
    }
    objects.sort_by(|left, right| left.hash.cmp(&right.hash));
    Ok(objects)
}

#[cfg(test)]
mod tests {
    use poph_types::HarnessConfig;
    use poph_types::Registry;
    use poph_types::metrics::BaseMetrics;

    use super::*;

    const SHA_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const SHA_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn s3_config(endpoint: &str, prefix: &str) -> MediaConfig {
        MediaConfig {
            backend: MediaBackend::S3,
            s3: Some(MediaS3Config {
                endpoint: endpoint.to_owned(),
                prefix: prefix.to_owned(),
                ..MediaS3Config::default()
            }),
            ..MediaConfig::default()
        }
    }

    fn lookup_ok(name: &str) -> Option<String> {
        match name {
            "POPH_MEDIA_S3_ACCESS_KEY" => Some("test-access".to_owned()),
            "POPH_MEDIA_S3_SECRET_KEY" => Some("test-secret-value".to_owned()),
            _ => None,
        }
    }

    #[test]
    fn key_layout_uses_prefix_org_and_hash() {
        let org: OrgId = "0199a11d-2000-7000-8000-000000000001".parse().expect("org");
        assert_eq!(
            object_key("", org, SHA_A),
            format!("orgs/{org}/attachments/{SHA_A}")
        );
        assert_eq!(
            object_key("sim-1/", org, SHA_A),
            format!("sim-1/orgs/{org}/attachments/{SHA_A}")
        );
        let disk = MediaStore::disk("/tmp/blobs");
        assert_eq!(
            disk.key(org, SHA_B),
            format!("orgs/{org}/attachments/{SHA_B}")
        );
        let s3 = MediaStore::s3(
            &s3_config("http://127.0.0.1:9000", "sim-2/").s3.expect("s3"),
            "test-access",
            Secret::new("test-secret-value".to_owned()),
            None,
        )
        .expect("store");
        assert_eq!(
            s3.key(org, SHA_B),
            format!("sim-2/orgs/{org}/attachments/{SHA_B}")
        );
        assert!(!s3.available());
        assert!(s3.is_s3());
    }

    #[test]
    fn disk_store_reads_the_local_copy_and_put_is_a_noop() {
        let folder = tempfile::tempdir().expect("temp dir");
        let org = OrgId::generate();
        let other = OrgId::generate();
        let blobs = folder.path();
        let org_folder = blobs.join(org.to_string());
        fs::create_dir_all(&org_folder).expect("org folder");
        fs::write(org_folder.join(SHA_A), b"media-bytes").expect("local copy");
        let store = MediaStore::disk(blobs);
        assert!(store.available());
        assert!(store.is_disk());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            assert_eq!(
                store.get(org, SHA_A, 1024).await.expect("reads"),
                b"media-bytes"
            );
            assert!(matches!(
                store.get(org, SHA_A, 4).await,
                Err(MediaError::TooLarge)
            ));
            assert!(matches!(
                store.get(org, SHA_B, 1024).await,
                Err(MediaError::NotFound)
            ));
            assert!(matches!(
                store.get(other, SHA_A, 1024).await,
                Err(MediaError::NotFound)
            ));
            store
                .put(org, SHA_B, "image/png", b"other")
                .await
                .expect("no-op put");
            assert!(!store.exists(org, SHA_B).await.expect("exists"));
            store.delete(org, SHA_A).await.expect("no-op delete");
            assert_eq!(store.list(org).await.expect("list"), Vec::new());
            assert!(matches!(
                store.get(org, "not-a-hash", 10).await,
                Err(MediaError::InvalidKey)
            ));
            assert!(matches!(
                store.get(org, &SHA_A.to_uppercase(), 10).await,
                Err(MediaError::InvalidKey)
            ));
        });
    }

    #[test]
    fn defaults_bounds_and_unknown_keys_match_the_prd() {
        let config = HarnessConfig::default();
        assert_eq!(config.media.max_file_bytes, 104_857_600);
        assert_eq!(config.media.backend, MediaBackend::Disk);
        assert!(config.media.s3.is_none());
        assert_eq!(config.validate(), Ok(()));
        let s3_defaults = MediaS3Config::default();
        assert_eq!(s3_defaults.endpoint, "http://127.0.0.1:9000");
        assert_eq!(s3_defaults.region, "us-east-1");
        assert_eq!(s3_defaults.bucket, "pop-harness-media");
        assert_eq!(s3_defaults.prefix, "");
        assert!(s3_defaults.path_style);
        assert_eq!(s3_defaults.access_key_env, "POPH_MEDIA_S3_ACCESS_KEY");
        assert_eq!(s3_defaults.secret_key_env, "POPH_MEDIA_S3_SECRET_KEY");

        for value in [1, 20_971_520, 104_857_600] {
            let mut candidate = HarnessConfig::default();
            candidate.media.max_file_bytes = value;
            assert_eq!(candidate.validate(), Ok(()), "{value}");
        }
        for value in [0, 104_857_601] {
            let mut candidate = HarnessConfig::default();
            candidate.media.max_file_bytes = value;
            assert!(matches!(
                candidate.validate(),
                Err(poph_types::DomainError::Validation {
                    field: "media.max_file_bytes",
                    ..
                })
            ));
        }

        let unknown = serde_json::from_str::<HarnessConfig>(
            r#"{"media": {"max_file_bytes": 100, "doesnotexist": 1}}"#,
        )
        .expect_err("unknown key");
        assert!(unknown.to_string().contains("doesnotexist"), "{unknown}");
        let unknown_s3 = serde_json::from_str::<HarnessConfig>(
            r#"{"media": {"backend": "s3", "s3": {"bucket": "b", "doesnotexist": 1}}}"#,
        )
        .expect_err("unknown s3 key");
        assert!(
            unknown_s3.to_string().contains("doesnotexist"),
            "{unknown_s3}"
        );
        let bad_backend = serde_json::from_str::<HarnessConfig>(r#"{"media": {"backend": "ftp"}}"#)
            .expect_err("bad backend");
        assert!(bad_backend.to_string().contains("ftp"), "{bad_backend}");
    }

    #[test]
    fn s3_backend_requires_the_section_endpoint_bucket_and_variable_names() {
        let mut missing_section = HarnessConfig::default();
        missing_section.media.backend = MediaBackend::S3;
        assert!(matches!(
            missing_section.validate(),
            Err(poph_types::DomainError::Validation {
                field: "media.s3",
                ..
            })
        ));

        let mut empty_endpoint = s3_config("", "");
        empty_endpoint.s3.as_mut().expect("s3").endpoint = String::new();
        assert!(matches!(
            empty_endpoint.validate(),
            Err(poph_types::DomainError::Validation {
                field: "media.s3.endpoint",
                ..
            })
        ));
        let mut bad_endpoint = s3_config("http://127.0.0.1:9000/path", "");
        bad_endpoint.s3.as_mut().expect("s3").endpoint = "http://127.0.0.1:9000/path".to_owned();
        assert!(matches!(
            bad_endpoint.validate(),
            Err(poph_types::DomainError::Validation {
                field: "media.s3.endpoint",
                ..
            })
        ));
        let mut userinfo = s3_config("http://user:pass@127.0.0.1:9000", "");
        userinfo.s3.as_mut().expect("s3").endpoint = "http://user:pass@127.0.0.1:9000".to_owned();
        assert!(matches!(
            userinfo.validate(),
            Err(poph_types::DomainError::Validation {
                field: "media.s3.endpoint",
                ..
            })
        ));
        let mut empty_bucket = s3_config("http://127.0.0.1:9000", "");
        empty_bucket.s3.as_mut().expect("s3").bucket = String::new();
        assert!(matches!(
            empty_bucket.validate(),
            Err(poph_types::DomainError::Validation {
                field: "media.s3.bucket",
                ..
            })
        ));
        let mut empty_access = s3_config("http://127.0.0.1:9000", "");
        empty_access.s3.as_mut().expect("s3").access_key_env = String::new();
        assert!(matches!(
            empty_access.validate(),
            Err(poph_types::DomainError::Validation {
                field: "media.s3.access_key_env",
                ..
            })
        ));
        let mut empty_secret = s3_config("http://127.0.0.1:9000", "");
        empty_secret.s3.as_mut().expect("s3").secret_key_env = String::new();
        assert!(matches!(
            empty_secret.validate(),
            Err(poph_types::DomainError::Validation {
                field: "media.s3.secret_key_env",
                ..
            })
        ));
        let mut leading_slash = s3_config("http://127.0.0.1:9000", "/bucket-prefix");
        leading_slash.s3.as_mut().expect("s3").prefix = "/bucket-prefix".to_owned();
        assert!(matches!(
            leading_slash.validate(),
            Err(poph_types::DomainError::Validation {
                field: "media.s3.prefix",
                ..
            })
        ));

        let mut valid = s3_config("http://127.0.0.1:9000/", "sim-1/");
        valid.s3.as_mut().expect("s3").region = "us-east-1".to_owned();
        assert_eq!(valid.validate(), Ok(()));
    }

    #[test]
    fn http_warning_only_for_non_loopback_endpoints() {
        for endpoint in ["http://minio.example:9000", "http://10.0.0.5:9000"] {
            let config = s3_config(endpoint, "");
            let warnings = config.startup_warnings();
            assert_eq!(warnings.len(), 1, "{endpoint}: {warnings:?}");
            assert!(warnings[0].contains("media.s3.endpoint"), "{warnings:?}");
            assert!(warnings[0].to_lowercase().contains("http"), "{warnings:?}");
        }
        for endpoint in [
            "http://127.0.0.1:9000",
            "http://localhost:9000",
            "http://[::1]:9000",
            "https://minio.example:9000",
        ] {
            let config = s3_config(endpoint, "");
            assert_eq!(config.validate(), Ok(()), "{endpoint}");
            assert!(
                config.startup_warnings().is_empty(),
                "{endpoint}: {:?}",
                config.startup_warnings()
            );
        }
        let disk = MediaConfig {
            s3: Some(MediaS3Config {
                endpoint: "http://minio.example:9000".to_owned(),
                ..MediaS3Config::default()
            }),
            ..MediaConfig::default()
        };
        assert!(disk.startup_warnings().is_empty());
    }

    #[test]
    fn missing_environment_variable_names_it_without_leaking_values() {
        let config = s3_config("http://127.0.0.1:9000", "");
        let error = MediaStore::from_config(&config, "/tmp/blobs", |_| None, None)
            .expect_err("missing variable");
        assert_eq!(
            error.to_string(),
            "environment variable POPH_MEDIA_S3_ACCESS_KEY is not set or is empty"
        );
        let error = MediaStore::from_config(
            &config,
            "/tmp/blobs",
            |name| (name == "POPH_MEDIA_S3_ACCESS_KEY").then(|| "test-access".to_owned()),
            None,
        )
        .expect_err("missing secret variable");
        assert_eq!(
            error.to_string(),
            "environment variable POPH_MEDIA_S3_SECRET_KEY is not set or is empty"
        );
        let error = MediaStore::from_config(
            &config,
            "/tmp/blobs",
            |name| {
                Some(
                    if name == "POPH_MEDIA_S3_SECRET_KEY" {
                        "  "
                    } else {
                        "value"
                    }
                    .to_owned(),
                )
            },
            None,
        )
        .expect_err("empty secret variable");
        assert!(error.to_string().contains("POPH_MEDIA_S3_SECRET_KEY"));

        let store =
            MediaStore::from_config(&config, "/tmp/blobs", lookup_ok, None).expect("s3 store");
        assert!(store.is_s3());
        assert!(!store.available());
        let text = format!("{store:?}");
        assert!(!text.contains("test-secret-value"), "{text}");
        assert!(!text.contains("test-access"), "{text}");
        MediaStore::from_config(&config, "/tmp/blobs", lookup_ok, None)
            .expect("resolved from environment");
    }

    #[test]
    fn custom_variable_names_are_honoured() {
        let mut config = s3_config("http://127.0.0.1:9000", "");
        let s3 = config.s3.as_mut().expect("s3");
        s3.access_key_env = "CUSTOM_ACCESS".to_owned();
        s3.secret_key_env = "CUSTOM_SECRET".to_owned();
        let error = MediaStore::from_config(&config, "/tmp/blobs", lookup_ok, None)
            .expect_err("custom names");
        assert!(error.to_string().contains("CUSTOM_ACCESS"), "{error}");
        let store = MediaStore::from_config(
            &config,
            "/tmp/blobs",
            |name| match name {
                "CUSTOM_ACCESS" => Some("custom-access".to_owned()),
                "CUSTOM_SECRET" => Some("custom-secret".to_owned()),
                _ => None,
            },
            None,
        )
        .expect("custom store");
        assert!(store.is_s3());
    }

    #[test]
    fn store_operations_record_metrics() {
        let folder = tempfile::tempdir().expect("temp dir");
        let org = OrgId::generate();
        let blobs = folder.path();
        let org_folder = blobs.join(org.to_string());
        fs::create_dir_all(&org_folder).expect("org folder");
        fs::write(org_folder.join(SHA_A), b"content").expect("blob");
        let registry = Registry::new();
        let metrics = BaseMetrics::register(&registry).expect("metrics");
        let store = MediaStore::from_config(
            &MediaConfig::default(),
            blobs,
            |_| None,
            Some(metrics.media.clone()),
        )
        .expect("disk store");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            store.get(org, SHA_A, 100).await.expect("read");
            let _ = store.get(org, SHA_B, 100).await;
            store.refresh_availability().await.expect("disk available");
        });
        let text = registry.render();
        assert!(
            text.contains("poph_media_store_ops_total{op=\"get\",outcome=\"ok\"} 1"),
            "{text}"
        );
        assert!(
            text.contains("poph_media_store_ops_total{op=\"get\",outcome=\"error\"} 1"),
            "{text}"
        );
        assert!(
            text.contains("poph_media_store_ops_total{op=\"head_bucket\",outcome=\"ok\"} 1"),
            "{text}"
        );
        assert!(text.contains("poph_media_uploads_total{source=\"console\",outcome=\"ok\"} 0"));
        assert!(text.contains("poph_media_pending_uploads 0"));
        metrics.media.set_pending_uploads(3);
        assert!(registry.render().contains("poph_media_pending_uploads 3"));
    }

    const SHA_C: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";

    #[test]
    fn agent_avatar_key_layout_is_disjoint_from_attachments() {
        let org: OrgId = "0199a11d-2000-7000-8000-000000000001".parse().expect("org");
        assert_eq!(
            agent_avatar_key("", org, SHA_A),
            format!("orgs/{org}/agent-avatars/{SHA_A}")
        );
        assert_eq!(
            agent_avatar_key("sim-1/", org, SHA_A),
            format!("sim-1/orgs/{org}/agent-avatars/{SHA_A}")
        );
        assert_ne!(agent_avatar_key("", org, SHA_A), object_key("", org, SHA_A));
        let disk = MediaStore::disk("/tmp/blobs");
        assert_eq!(
            disk.agent_avatar_key(org, SHA_B),
            format!("orgs/{org}/agent-avatars/{SHA_B}")
        );
        let s3 = MediaStore::s3(
            &s3_config("http://127.0.0.1:9000", "sim-2/").s3.expect("s3"),
            "test-access",
            Secret::new("test-secret-value".to_owned()),
            None,
        )
        .expect("store");
        assert_eq!(
            s3.agent_avatar_key(org, SHA_B),
            format!("sim-2/orgs/{org}/agent-avatars/{SHA_B}")
        );
        assert!(s3.agent_avatar_key(org, SHA_B).contains("/agent-avatars/"));
        assert!(!s3.agent_avatar_key(org, SHA_B).contains("/attachments/"));
    }

    #[test]
    fn disk_agent_avatar_round_trip_with_private_modes() {
        let folder = tempfile::tempdir().expect("temp dir");
        let org = OrgId::generate();
        let store = MediaStore::disk(folder.path());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            assert_eq!(
                store
                    .list_agent_avatars(org)
                    .await
                    .expect("empty avatar list"),
                Vec::new()
            );
            store
                .put_agent_avatar(org, SHA_A, "image/png", b"avatar-bytes")
                .await
                .expect("put avatar");
            store
                .put_agent_avatar(org, SHA_A, "image/png", b"avatar-bytes")
                .await
                .expect("repeat put avatar");
            let path = folder
                .path()
                .join("agent-avatars")
                .join(org.to_string())
                .join(SHA_A);
            assert!(path.is_file(), "{path:?}");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    fs::metadata(&path)
                        .expect("file metadata")
                        .permissions()
                        .mode()
                        & 0o777,
                    0o600
                );
                let org_dir = path.parent().expect("org dir");
                assert_eq!(
                    fs::metadata(org_dir)
                        .expect("org dir metadata")
                        .permissions()
                        .mode()
                        & 0o777,
                    0o700
                );
                let parent = org_dir.parent().expect("avatars dir");
                assert_eq!(
                    fs::metadata(parent)
                        .expect("avatars dir metadata")
                        .permissions()
                        .mode()
                        & 0o777,
                    0o700
                );
            }
            assert!(
                store
                    .exists_agent_avatar(org, SHA_A)
                    .await
                    .expect("avatar exists")
            );
            assert_eq!(
                store
                    .get_agent_avatar(org, SHA_A, 1024)
                    .await
                    .expect("read avatar"),
                b"avatar-bytes"
            );
            assert!(matches!(
                store.get_agent_avatar(org, SHA_A, 4).await,
                Err(MediaError::TooLarge)
            ));
            store
                .put_agent_avatar(org, SHA_A, "image/png", b"newer-bytes")
                .await
                .expect("overwrite avatar");
            assert_eq!(
                store
                    .get_agent_avatar(org, SHA_A, 1024)
                    .await
                    .expect("read overwritten avatar"),
                b"newer-bytes"
            );
            let listed = store.list_agent_avatars(org).await.expect("list avatars");
            assert_eq!(listed.len(), 1);
            assert_eq!(listed[0].hash, SHA_A);
            assert_eq!(listed[0].key, agent_avatar_key("", org, SHA_A));
            assert_eq!(listed[0].size, Some(11));
            assert_eq!(listed[0].last_modified, None);
            store
                .delete_agent_avatar(org, SHA_A)
                .await
                .expect("delete avatar");
            assert!(!path.exists());
            assert!(
                !store
                    .exists_agent_avatar(org, SHA_A)
                    .await
                    .expect("avatar gone")
            );
            store
                .delete_agent_avatar(org, SHA_A)
                .await
                .expect("delete avatar is idempotent");
            assert_eq!(
                store
                    .list_agent_avatars(org)
                    .await
                    .expect("avatar list after delete"),
                Vec::new()
            );
            assert!(matches!(
                store.get_agent_avatar(org, SHA_A, 10).await,
                Err(MediaError::NotFound)
            ));
        });
    }

    #[test]
    fn disk_agent_avatar_listing_ignores_attachments_and_stray_files() {
        let folder = tempfile::tempdir().expect("temp dir");
        let org = OrgId::generate();
        let blobs = folder.path();
        let org_folder = blobs.join(org.to_string());
        fs::create_dir_all(&org_folder).expect("org folder");
        fs::write(org_folder.join(SHA_A), b"attachment-bytes").expect("attachment blob");
        let store = MediaStore::disk(blobs);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            store
                .put_agent_avatar(org, SHA_B, "image/jpeg", b"avatar-bytes")
                .await
                .expect("put avatar");
            let dir = blobs.join("agent-avatars").join(org.to_string());
            fs::write(dir.join(format!(".{SHA_B}.1.1.tmp")), b"partial").expect("stray temp");
            fs::write(dir.join("notes.txt"), b"notes").expect("stray file");
            fs::create_dir(dir.join(SHA_C)).expect("stray directory");
            let listed = store.list_agent_avatars(org).await.expect("list avatars");
            assert_eq!(listed.len(), 1);
            assert_eq!(listed[0].hash, SHA_B);
            drop(store);
            let store = MediaStore::disk(blobs);
            assert_eq!(
                store.get(org, SHA_A, 1024).await.expect("attachment read"),
                b"attachment-bytes"
            );
            assert_eq!(store.list(org).await.expect("attachment list"), Vec::new());
        });
    }

    #[test]
    fn agent_avatar_operations_refuse_invalid_hashes_before_touching_storage() {
        let folder = tempfile::tempdir().expect("temp dir");
        let org = OrgId::generate();
        let disk = MediaStore::disk(folder.path());
        let s3 = MediaStore::s3(
            &s3_config("http://127.0.0.1:1", "down/").s3.expect("s3"),
            "test-access",
            Secret::new("test-secret-value".to_owned()),
            None,
        )
        .expect("store");
        let invalid = [
            String::new(),
            "abc".to_owned(),
            "../escape".to_owned(),
            "a/b".to_owned(),
            "..".to_owned(),
            SHA_A.to_uppercase(),
            "a".repeat(63),
            "a".repeat(65),
            "g".repeat(64),
            ".hidden".to_owned(),
            "a\\b".to_owned(),
        ];
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            for sha in &invalid {
                assert!(matches!(
                    disk.put_agent_avatar(org, sha, "image/png", b"x").await,
                    Err(MediaError::InvalidKey)
                ));
                assert!(matches!(
                    disk.get_agent_avatar(org, sha, 10).await,
                    Err(MediaError::InvalidKey)
                ));
                assert!(matches!(
                    disk.exists_agent_avatar(org, sha).await,
                    Err(MediaError::InvalidKey)
                ));
                assert!(matches!(
                    disk.delete_agent_avatar(org, sha).await,
                    Err(MediaError::InvalidKey)
                ));
                assert!(matches!(
                    s3.put_agent_avatar(org, sha, "image/png", b"x").await,
                    Err(MediaError::InvalidKey)
                ));
                assert!(matches!(
                    s3.get_agent_avatar(org, sha, 10).await,
                    Err(MediaError::InvalidKey)
                ));
                assert!(matches!(
                    s3.exists_agent_avatar(org, sha).await,
                    Err(MediaError::InvalidKey)
                ));
                assert!(matches!(
                    s3.delete_agent_avatar(org, sha).await,
                    Err(MediaError::InvalidKey)
                ));
            }
            assert_eq!(
                disk.list_agent_avatars(org)
                    .await
                    .expect("nothing was written"),
                Vec::new()
            );
        });
    }
}
