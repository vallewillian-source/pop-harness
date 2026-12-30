use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use poph_types::HarnessConfig;
use serde::{Deserialize, Serialize};
use tokio::task::JoinHandle;

use crate::ServerState;
use crate::instance_settings::write_private_atomic;

pub const RELEASE_FILE_URL: &str =
    "https://github.com/vallewillian-source/pop-harness/releases/latest/download/update.json";
pub const CACHE_FILE: &str = "update-check.json";
pub const CHECK_INTERVAL_MS: i64 = 24 * 60 * 60 * 1000;
pub const TICK_INTERVAL: Duration = Duration::from_secs(3600);
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
pub const MAX_RESPONSE_BYTES: usize = 64 * 1024;
const MAX_REDIRECTS: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ReleaseFile {
    version: String,
    #[serde(default)]
    urgent: bool,
    #[serde(default)]
    notes: BTreeMap<String, String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    command: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct UpdateCache {
    #[serde(default)]
    last_attempt_at: Option<i64>,
    #[serde(default)]
    checked_at: Option<i64>,
    #[serde(default)]
    latest_version: Option<String>,
    #[serde(default)]
    urgent: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    notes: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    command: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateStatus {
    pub enabled: bool,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub available: bool,
    pub urgent: bool,
    pub checked_at: Option<i64>,
    pub notes: BTreeMap<String, String>,
    pub url: Option<String>,
    pub command: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Option<String>,
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.major
            .cmp(&other.major)
            .then(self.minor.cmp(&other.minor))
            .then(self.patch.cmp(&other.patch))
            .then_with(|| compare_prerelease(self.pre.as_deref(), other.pre.as_deref()))
    }
}

fn compare_prerelease(left: Option<&str>, right: Option<&str>) -> Ordering {
    match (left, right) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(left), Some(right)) => {
            let mut left_parts = left.split('.');
            let mut right_parts = right.split('.');
            loop {
                match (left_parts.next(), right_parts.next()) {
                    (None, None) => return Ordering::Equal,
                    (None, Some(_)) => return Ordering::Less,
                    (Some(_), None) => return Ordering::Greater,
                    (Some(left_part), Some(right_part)) => {
                        let ordering = match (left_part.parse::<u64>(), right_part.parse::<u64>()) {
                            (Ok(left_number), Ok(right_number)) => left_number.cmp(&right_number),
                            (Ok(_), Err(_)) => Ordering::Less,
                            (Err(_), Ok(_)) => Ordering::Greater,
                            (Err(_), Err(_)) => left_part.cmp(right_part),
                        };
                        if ordering != Ordering::Equal {
                            return ordering;
                        }
                    }
                }
            }
        }
    }
}

pub fn parse_version(text: &str) -> Option<Version> {
    let text = text.trim();
    let text = text
        .strip_prefix('v')
        .or_else(|| text.strip_prefix('V'))
        .unwrap_or(text);
    let without_build = text.split_once('+').map_or(text, |(core, _)| core);
    let (core, prerelease) = match without_build.split_once('-') {
        Some((core, prerelease)) => (core, Some(prerelease)),
        None => (without_build, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    if let Some(prerelease) = prerelease
        && (prerelease.is_empty() || prerelease.split('.').any(str::is_empty))
    {
        return None;
    }
    Some(Version {
        major,
        minor,
        patch,
        pre: prerelease.map(str::to_owned),
    })
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    let (Some(latest), Some(current)) = (parse_version(latest), parse_version(current)) else {
        return false;
    };
    latest > current
}

pub fn is_due(last_attempt_at: Option<i64>, now_ms: i64) -> bool {
    match last_attempt_at {
        None => true,
        Some(last) => now_ms.saturating_sub(last) >= CHECK_INTERVAL_MS,
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn http_client(timeout: Duration, bypass_proxy: bool) -> reqwest::Client {
    let mut builder = reqwest::Client::builder()
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::limited(MAX_REDIRECTS));
    if bypass_proxy {
        builder = builder.no_proxy();
    }
    builder.build().unwrap_or_else(|_| reqwest::Client::new())
}

fn read_cache(path: &Path) -> Option<UpdateCache> {
    let text = fs::read_to_string(path).ok()?;
    let mut cache: UpdateCache = serde_json::from_str(&text).ok()?;
    if cache
        .latest_version
        .as_deref()
        .is_some_and(|version| parse_version(version).is_none())
    {
        cache.checked_at = None;
        cache.latest_version = None;
        cache.urgent = false;
        cache.notes.clear();
        cache.url = None;
        cache.command = None;
    }
    Some(cache)
}

fn write_cache(path: &Path, cache: &UpdateCache) -> Result<(), String> {
    let mut text = serde_json::to_string_pretty(cache).map_err(|error| error.to_string())?;
    text.push('\n');
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    write_private_atomic(path, text.as_bytes())
}

fn normalize_release(mut release: ReleaseFile) -> Result<ReleaseFile, String> {
    release.version = release.version.trim().to_owned();
    if parse_version(&release.version).is_none() {
        return Err("release file carries an invalid version".to_owned());
    }
    release.notes = release
        .notes
        .into_iter()
        .filter_map(|(locale, text)| {
            let locale = locale.trim().to_owned();
            (!locale.is_empty()).then_some((locale, text))
        })
        .collect();
    release.url = release
        .url
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    release.command = release
        .command
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    Ok(release)
}

pub struct UpdateCheck {
    enabled: bool,
    source_url: String,
    cache_path: Option<PathBuf>,
    http: reqwest::Client,
    state: Mutex<UpdateCache>,
}

impl UpdateCheck {
    pub fn from_config(config: &HarnessConfig) -> Self {
        let enabled = config.update_check_enabled();
        let cache_path = if enabled {
            Some(config.data.directory.join(CACHE_FILE))
        } else {
            None
        };
        let cache = if enabled {
            cache_path
                .as_deref()
                .and_then(read_cache)
                .unwrap_or_default()
        } else {
            UpdateCache::default()
        };
        Self {
            enabled,
            source_url: RELEASE_FILE_URL.to_owned(),
            cache_path,
            http: http_client(REQUEST_TIMEOUT, false),
            state: Mutex::new(cache),
        }
    }

    #[doc(hidden)]
    pub fn for_test(
        url: impl Into<String>,
        cache_path: Option<PathBuf>,
        enabled: bool,
        timeout: Duration,
    ) -> Self {
        let cache_path = if enabled { cache_path } else { None };
        let cache = if enabled {
            cache_path
                .as_deref()
                .and_then(read_cache)
                .unwrap_or_default()
        } else {
            UpdateCache::default()
        };
        Self {
            enabled,
            source_url: url.into(),
            cache_path,
            http: http_client(timeout, true),
            state: Mutex::new(cache),
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn status(&self, current_version: &str) -> UpdateStatus {
        let cache = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone();
        let available = cache
            .latest_version
            .as_deref()
            .is_some_and(|latest| is_newer(latest, current_version));
        UpdateStatus {
            enabled: self.enabled,
            current_version: current_version.to_owned(),
            latest_version: cache.latest_version,
            available,
            urgent: available && cache.urgent,
            checked_at: cache.checked_at,
            notes: cache.notes,
            url: cache.url,
            command: cache.command,
        }
    }

    fn build_request(&self) -> Result<reqwest::Request, reqwest::Error> {
        self.http
            .get(&self.source_url)
            .header(reqwest::header::ACCEPT, "application/json")
            .build()
    }

    async fn fetch_release_result(&self) -> Result<ReleaseFile, String> {
        let request = self.build_request().map_err(|error| error.to_string())?;
        let mut response = self
            .http
            .execute(request)
            .await
            .map_err(|error| error.to_string())?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("http status {}", status.as_u16()));
        }
        if response
            .content_length()
            .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
        {
            return Err("response above the cap".to_owned());
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
            if body.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
                return Err("response above the cap".to_owned());
            }
            body.extend_from_slice(&chunk);
        }
        let release: ReleaseFile =
            serde_json::from_slice(&body).map_err(|error| error.to_string())?;
        normalize_release(release)
    }

    pub async fn maybe_check(&self, now_ms: i64) -> bool {
        if !self.enabled {
            return false;
        }
        {
            let mut cache = self
                .state
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            if !is_due(cache.last_attempt_at, now_ms) {
                return false;
            }
            cache.last_attempt_at = Some(now_ms);
            self.persist(&cache);
        }
        match self.fetch_release_result().await {
            Ok(release) => {
                let mut cache = self
                    .state
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner());
                cache.checked_at = Some(now_ms);
                cache.latest_version = Some(release.version);
                cache.urgent = release.urgent;
                cache.notes = release.notes;
                cache.url = release.url;
                cache.command = release.command;
                self.persist(&cache);
            }
            Err(reason) => {
                tracing::debug!(
                    target: "poph_server::update_check",
                    %reason,
                    "update check failed"
                );
            }
        }
        true
    }

    fn persist(&self, cache: &UpdateCache) {
        let Some(path) = &self.cache_path else {
            return;
        };
        if let Err(error) = write_cache(path, cache) {
            tracing::debug!(
                target: "poph_server::update_check",
                %error,
                "could not persist the update check cache"
            );
        }
    }
}

pub fn start(state: &ServerState) -> Option<JoinHandle<()>> {
    let check = Arc::clone(state.update_check());
    if !check.is_enabled() {
        return None;
    }
    let mut shutdown = state.shutdown_signal();
    Some(tokio::spawn(async move {
        let mut ticker = tokio::time::interval(TICK_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        break;
                    }
                }
                _ = ticker.tick() => {
                    check.maybe_check(now_ms()).await;
                }
            }
        }
    }))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use axum::Router;
    use axum::body::Bytes;
    use axum::extract::State;
    use axum::http::{HeaderMap, Method, StatusCode, Uri};
    use axum::response::{IntoResponse, Response};
    use axum::routing::get;

    use super::*;

    #[derive(Clone)]
    struct FakeUpdate {
        status: StatusCode,
        body: String,
        delay: Option<Duration>,
        requests: Arc<Mutex<Vec<RecordedRequest>>>,
        counter: Arc<AtomicUsize>,
    }

    #[derive(Debug, Clone)]
    struct RecordedRequest {
        method: String,
        uri: String,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    }

    async fn handle(
        State(fake): State<FakeUpdate>,
        method: Method,
        uri: Uri,
        headers: HeaderMap,
        body: Bytes,
    ) -> Response {
        fake.counter.fetch_add(1, Ordering::SeqCst);
        fake.requests
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push(RecordedRequest {
                method: method.to_string(),
                uri: uri.to_string(),
                headers: headers
                    .iter()
                    .filter_map(|(name, value)| {
                        value
                            .to_str()
                            .ok()
                            .map(|value| (name.to_string(), value.to_owned()))
                    })
                    .collect(),
                body: body.to_vec(),
            });
        if let Some(delay) = fake.delay {
            tokio::time::sleep(delay).await;
        }
        (
            fake.status,
            [(axum::http::header::CONTENT_TYPE, "application/json")],
            fake.body.clone(),
        )
            .into_response()
    }

    struct FakeServer {
        url: String,
        requests: Arc<Mutex<Vec<RecordedRequest>>>,
        counter: Arc<AtomicUsize>,
    }

    impl FakeServer {
        async fn start(status: StatusCode, body: &str, delay: Option<Duration>) -> Self {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind fake update server");
            let address = listener.local_addr().expect("local address");
            let requests = Arc::new(Mutex::new(Vec::new()));
            let counter = Arc::new(AtomicUsize::new(0));
            let fake = FakeUpdate {
                status,
                body: body.to_owned(),
                delay,
                requests: Arc::clone(&requests),
                counter: Arc::clone(&counter),
            };
            let app = Router::new()
                .route("/update.json", get(handle))
                .with_state(fake);
            tokio::spawn(async move {
                let _ = axum::serve(listener, app).await;
            });
            Self {
                url: format!("http://{address}/update.json"),
                requests,
                counter,
            }
        }

        fn count(&self) -> usize {
            self.counter.load(Ordering::SeqCst)
        }

        fn recorded(&self) -> Vec<RecordedRequest> {
            self.requests
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .clone()
        }
    }

    fn temp_cache(name: &str) -> PathBuf {
        static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "poph-update-check-{name}-{}-{stamp}-{sequence}.json",
            std::process::id()
        ))
    }

    fn newer_major() -> String {
        let current = parse_version(env!("CARGO_PKG_VERSION")).expect("crate version");
        format!("{}.0.0", current.major + 100)
    }

    #[test]
    fn version_ordering_and_parsing() {
        assert!(is_newer("0.5.2", "0.5.1"));
        assert!(is_newer("v0.6.0", "0.5.9"));
        assert!(is_newer("1.0.0", "0.99.99"));
        assert!(!is_newer("0.5.1", "0.5.1"));
        assert!(!is_newer("0.5.0", "0.5.1"));
        assert!(is_newer("0.5.1", "0.5.1-rc.1"));
        assert!(!is_newer("0.5.1-rc.2", "0.5.1-rc.10"));
        assert!(is_newer("0.5.1-rc.10", "0.5.1-rc.2"));
        assert_eq!(
            parse_version("  v0.5.1+build.7 ").map(|v| (v.major, v.minor, v.patch)),
            Some((0, 5, 1))
        );
        assert!(parse_version("0.5").is_none());
        assert!(parse_version("0.5.x").is_none());
        assert!(parse_version("0.5.1-").is_none());
        assert!(!is_newer("invalid", "0.5.0"));
        assert!(!is_newer("0.6.0", "invalid"));
    }

    #[test]
    fn due_only_after_a_full_day() {
        assert!(is_due(None, 1_000));
        assert!(!is_due(Some(1_000), 1_000));
        assert!(!is_due(Some(1_000), 1_000 + CHECK_INTERVAL_MS - 1));
        assert!(is_due(Some(1_000), 1_000 + CHECK_INTERVAL_MS));
        assert!(!is_due(Some(1_000 + CHECK_INTERVAL_MS), 1_000));
    }

    #[test]
    fn request_is_a_plain_get_without_identification() {
        let check = UpdateCheck::for_test(
            "http://127.0.0.1:9/update.json",
            None,
            true,
            Duration::from_millis(100),
        );
        let request = check.build_request().expect("request");
        assert_eq!(request.method(), reqwest::Method::GET);
        assert_eq!(request.url().as_str(), "http://127.0.0.1:9/update.json");
        assert!(request.url().query().is_none());
        assert!(request.body().is_none());
        let prohibited = [
            poph_server_version(),
            "POP Harness".to_owned(),
            "pop-harness".to_owned(),
        ];
        for (name, value) in request.headers() {
            let name = name.as_str().to_ascii_lowercase();
            assert_ne!(name, "authorization");
            assert_ne!(name, "cookie");
            assert_ne!(name, "user-agent");
            let value = value.to_str().unwrap_or_default();
            for token in &prohibited {
                assert!(
                    !value.contains(token.as_str()),
                    "header {name} leaks {token}"
                );
            }
        }
        assert_eq!(
            request
                .headers()
                .get(reqwest::header::ACCEPT)
                .and_then(|v| v.to_str().ok()),
            Some("application/json")
        );
    }

    fn poph_server_version() -> String {
        env!("CARGO_PKG_VERSION").to_owned()
    }

    #[tokio::test]
    async fn disabled_check_never_requests() {
        let server = FakeServer::start(StatusCode::OK, "{}", None).await;
        let check = UpdateCheck::for_test(&server.url, None, false, Duration::from_millis(200));
        assert!(!check.is_enabled());
        assert!(!check.maybe_check(0).await);
        assert!(!check.maybe_check(CHECK_INTERVAL_MS).await);
        assert_eq!(server.count(), 0);
        let status = check.status("0.5.0");
        assert!(!status.enabled);
        assert_eq!(status.latest_version, None);
        assert!(!status.available);
        assert!(!status.urgent);
        assert_eq!(status.checked_at, None);
    }

    #[tokio::test]
    async fn successful_check_updates_state_persists_and_runs_at_most_daily() {
        let upcoming = newer_major();
        let body = serde_json::json!({
            "version": upcoming,
            "urgent": true,
            "notes": {"en": "Faster replies", "pt-BR": "Respostas mais rapidas"},
            "url": "https://github.com/vallewillian-source/pop-harness/releases/tag/v99",
            "command": "bash deploy/update.sh"
        })
        .to_string();
        let server = FakeServer::start(StatusCode::OK, &body, None).await;
        let cache = temp_cache("success");
        let check = UpdateCheck::for_test(
            &server.url,
            Some(cache.clone()),
            true,
            Duration::from_millis(500),
        );

        let start = 1_000_000;
        assert!(check.maybe_check(start).await);
        assert_eq!(server.count(), 1);
        let status = check.status("0.5.0");
        assert!(status.enabled);
        assert_eq!(status.current_version, "0.5.0");
        assert_eq!(status.latest_version.as_deref(), Some(upcoming.as_str()));
        assert!(status.available);
        assert!(status.urgent);
        assert_eq!(status.checked_at, Some(start));
        assert_eq!(
            status.notes.get("en").map(String::as_str),
            Some("Faster replies")
        );
        assert_eq!(
            status.url.as_deref(),
            Some("https://github.com/vallewillian-source/pop-harness/releases/tag/v99")
        );
        assert_eq!(status.command.as_deref(), Some("bash deploy/update.sh"));

        let raw = fs::read_to_string(&cache).expect("cache written");
        let persisted: UpdateCache = serde_json::from_str(&raw).expect("cache json");
        assert_eq!(persisted.last_attempt_at, Some(start));
        assert_eq!(persisted.latest_version.as_deref(), Some(upcoming.as_str()));
        assert!(persisted.urgent);

        assert!(!check.maybe_check(start + CHECK_INTERVAL_MS - 1).await);
        assert_eq!(server.count(), 1);

        let reloaded = UpdateCheck::for_test(
            &server.url,
            Some(cache.clone()),
            true,
            Duration::from_millis(500),
        );
        assert_eq!(
            reloaded.status("0.5.0").latest_version.as_deref(),
            Some(upcoming.as_str())
        );
        assert!(!reloaded.maybe_check(start + 60_000).await);
        assert_eq!(server.count(), 1);

        assert!(reloaded.maybe_check(start + CHECK_INTERVAL_MS).await);
        assert_eq!(server.count(), 2);

        let recorded = server.recorded();
        let request = &recorded[0];
        assert_eq!(request.method, "GET");
        assert_eq!(request.uri, "/update.json");
        assert!(request.body.is_empty());
        let prohibited = [
            poph_server_version(),
            "POP Harness".to_owned(),
            "pop-harness".to_owned(),
        ];
        for (name, value) in &request.headers {
            let lower = name.to_ascii_lowercase();
            assert_ne!(lower, "user-agent");
            assert_ne!(lower, "authorization");
            assert_ne!(lower, "cookie");
            for token in &prohibited {
                assert!(
                    !value.contains(token.as_str()),
                    "sent header {name}: {value}"
                );
            }
        }
        let _ = fs::remove_file(&cache);
    }

    #[tokio::test]
    async fn same_or_older_release_is_not_available() {
        let body =
            serde_json::json!({"version": env!("CARGO_PKG_VERSION"), "urgent": true}).to_string();
        let server = FakeServer::start(StatusCode::OK, &body, None).await;
        let check = UpdateCheck::for_test(&server.url, None, true, Duration::from_millis(500));
        assert!(check.maybe_check(10).await);
        let status = check.status(env!("CARGO_PKG_VERSION"));
        assert!(!status.available);
        assert!(!status.urgent);
        assert_eq!(
            status.latest_version.as_deref(),
            Some(env!("CARGO_PKG_VERSION"))
        );

        let body = serde_json::json!({"version": "0.0.1", "urgent": true}).to_string();
        let server = FakeServer::start(StatusCode::OK, &body, None).await;
        let older = UpdateCheck::for_test(&server.url, None, true, Duration::from_millis(500));
        assert!(older.maybe_check(10).await);
        let status = older.status("0.5.0");
        assert!(!status.available);
        assert!(!status.urgent);
    }

    #[tokio::test]
    async fn failures_are_silent_and_keep_the_daily_limit() {
        let server = FakeServer::start(StatusCode::INTERNAL_SERVER_ERROR, "boom", None).await;
        let cache = temp_cache("failure");
        let check = UpdateCheck::for_test(
            &server.url,
            Some(cache.clone()),
            true,
            Duration::from_millis(500),
        );
        assert!(check.maybe_check(100).await);
        assert_eq!(server.count(), 1);
        let status = check.status("0.5.0");
        assert_eq!(status.latest_version, None);
        assert!(!status.available);
        assert!(!status.urgent);
        assert_eq!(status.checked_at, None);

        assert!(!check.maybe_check(100 + 3_600_000).await);
        assert_eq!(server.count(), 1);
        assert!(check.maybe_check(100 + CHECK_INTERVAL_MS).await);
        assert_eq!(server.count(), 2);

        let malformed = FakeServer::start(StatusCode::OK, "not json", None).await;
        let bad = UpdateCheck::for_test(&malformed.url, None, true, Duration::from_millis(500));
        assert!(bad.maybe_check(5).await);
        assert_eq!(bad.status("0.5.0").latest_version, None);

        let invalid =
            FakeServer::start(StatusCode::OK, r#"{"version":"not-a-version"}"#, None).await;
        let bad = UpdateCheck::for_test(&invalid.url, None, true, Duration::from_millis(500));
        assert!(bad.maybe_check(5).await);
        assert_eq!(bad.status("0.5.0").latest_version, None);
        let _ = fs::remove_file(&cache);
    }

    #[tokio::test]
    async fn slow_server_times_out_without_blocking_or_panicking() {
        let server = FakeServer::start(StatusCode::OK, "{}", Some(Duration::from_secs(5))).await;
        let check = UpdateCheck::for_test(&server.url, None, true, Duration::from_millis(150));
        let started = std::time::Instant::now();
        assert!(check.maybe_check(42).await);
        let elapsed = started.elapsed();
        assert!(
            elapsed >= Duration::from_millis(100),
            "ended too early: {elapsed:?}"
        );
        assert!(
            elapsed < Duration::from_secs(2),
            "timeout did not apply: {elapsed:?}"
        );
        assert_eq!(server.count(), 1);
        let status = check.status("0.5.0");
        assert_eq!(status.latest_version, None);
        assert!(!status.available);
    }

    #[tokio::test]
    async fn unreachable_server_fails_silently() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let address = listener.local_addr().expect("local address");
        drop(listener);
        let check = UpdateCheck::for_test(
            format!("http://{address}/update.json"),
            None,
            true,
            Duration::from_millis(300),
        );
        assert!(check.maybe_check(77).await);
        assert_eq!(check.status("0.5.0").latest_version, None);
    }
}
