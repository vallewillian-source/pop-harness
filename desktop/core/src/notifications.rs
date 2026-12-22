use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use url::Url;

pub const NOTIFICATION_TITLE_MAX: usize = 120;
pub const NOTIFICATION_BODY_MAX: usize = 240;
pub const NOTIFICATION_URL_MAX: usize = 2048;
pub const NOTIFICATION_RATE_LIMIT: usize = 10;
pub const NOTIFICATION_RATE_WINDOW_MS: u64 = 10_000;
pub const FAKE_NOTIFIER_ENV: &str = "POPH_SMOKE_FAKE_NOTIFIER_LOG";
pub const FAKE_NOTIFIER_FLAG: &str = "--pop-smoke-notifier";
pub const NOTIFIER_ICON_MAX_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_LIVE_NOTIFICATIONS: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeNotificationOptions {
    pub title: String,
    pub body: String,
    pub tag: String,
    pub url: String,
    pub silent: bool,
    pub icon: Option<String>,
}

pub trait NativeNotification: Send + Sync {
    fn on_click(&self, listener: Box<dyn Fn() + Send + Sync>);
    fn on_close(&self, listener: Box<dyn Fn() + Send + Sync>);
    fn on_failed(&self, listener: Box<dyn Fn() + Send + Sync>);
    fn show(&self) -> Result<(), String>;
    fn close(&self);
}

pub trait NotificationBackend: Send + Sync {
    fn is_supported(&self) -> bool;
    fn create(
        &self,
        options: NativeNotificationOptions,
    ) -> Result<Arc<dyn NativeNotification>, String>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedNotification {
    pub title: String,
    pub body: String,
    pub tag: String,
    pub url: String,
    pub silent: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationPlatform {
    Linux,
    MacOs,
    Windows,
}

type ServerOriginFn = Box<dyn Fn() -> Option<String> + Send + Sync>;
type SenderUrlFn = Box<dyn Fn(&str) -> Option<String> + Send + Sync>;
type CallbackFn = Box<dyn Fn() + Send + Sync>;
type ActivateFn = Box<dyn Fn(&str, &str) + Send + Sync>;
type ClockFn = Box<dyn Fn() -> u64 + Send + Sync>;

pub struct ConsoleNotificationDeps {
    pub backend: Arc<dyn NotificationBackend>,
    pub get_server_origin: ServerOriginFn,
    pub get_sender_url: SenderUrlFn,
    pub present_window: CallbackFn,
    pub focus_app: CallbackFn,
    pub flash_window: CallbackFn,
    pub send_activate: ActivateFn,
    pub platform: NotificationPlatform,
    pub icon_path: Option<String>,
    pub now_ms: ClockFn,
}

struct ParsedServerOrigin {
    base: Url,
    origin: String,
}

fn parse_server_origin(server_origin: Option<&str>) -> Option<ParsedServerOrigin> {
    let server_origin = server_origin?;
    if server_origin.is_empty() {
        return None;
    }
    let base = Url::parse(server_origin).ok()?;
    if base.scheme() != "http" && base.scheme() != "https" {
        return None;
    }
    if !base.username().is_empty() || base.password().is_some() {
        return None;
    }
    let origin = base.origin().ascii_serialization();
    if server_origin != origin {
        return None;
    }
    Some(ParsedServerOrigin { base, origin })
}

fn url_matches_server_origin(value: &str, origin: &str) -> bool {
    if value.is_empty() {
        return false;
    }
    let Ok(parsed) = Url::parse(value) else {
        return false;
    };
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    parsed.origin().ascii_serialization() == origin
}

pub fn is_trusted_sender_url(url: &str, server_origin: Option<&str>) -> bool {
    let Some(server) = parse_server_origin(server_origin) else {
        return false;
    };
    url_matches_server_origin(url, &server.origin)
}

pub fn is_same_origin_notification_path(url: &str, server_origin: Option<&str>) -> bool {
    let length = url.chars().count();
    if length == 0 || length > NOTIFICATION_URL_MAX {
        return false;
    }
    if !url.starts_with('/') || url.starts_with("//") {
        return false;
    }
    if url.contains('\\') {
        return false;
    }
    if url
        .chars()
        .any(|character| (character as u32) <= 0x1f || character == '\u{7f}')
    {
        return false;
    }
    let Some(server) = parse_server_origin(server_origin) else {
        return false;
    };
    let Ok(joined) = server.base.join(url) else {
        return false;
    };
    joined.origin().ascii_serialization() == server.origin
}

fn is_valid_tag(tag: &str) -> bool {
    let length = tag.chars().count();
    if length == 0 || length > 64 {
        return false;
    }
    if tag
        .chars()
        .any(|character| character == '\r' || character == '\n')
    {
        return false;
    }
    tag.chars().all(|character| {
        character.is_ascii_alphanumeric()
            || character == ':'
            || character == '_'
            || character == '-'
    })
}

pub fn validate_notification_input(
    input: &Value,
    server_origin: Option<&str>,
) -> Option<ValidatedNotification> {
    let map = input.as_object()?;
    let title = map.get("title").and_then(Value::as_str)?;
    if title.is_empty() || title.chars().count() > NOTIFICATION_TITLE_MAX {
        return None;
    }
    let body = map.get("body").and_then(Value::as_str)?;
    if body.chars().count() > NOTIFICATION_BODY_MAX {
        return None;
    }
    let tag = map.get("tag").and_then(Value::as_str)?;
    if !is_valid_tag(tag) {
        return None;
    }
    let url = map.get("url").and_then(Value::as_str)?;
    if !is_same_origin_notification_path(url, server_origin) {
        return None;
    }
    let silent = match map.get("silent") {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(_) => return None,
    };
    Some(ValidatedNotification {
        title: title.to_string(),
        body: body.to_string(),
        tag: tag.to_string(),
        url: url.to_string(),
        silent,
    })
}

pub fn resolve_notification_icon(profile_dir: &Path) -> Option<String> {
    let path = profile_dir.join("icons").join("icon.png");
    let metadata = fs::metadata(&path).ok()?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > NOTIFIER_ICON_MAX_BYTES {
        return None;
    }
    path.to_str().map(str::to_string)
}

pub fn resolve_fake_notifier_log_path(
    env_value: Option<&str>,
    is_packaged: bool,
    argv: &[String],
    debug_build: bool,
    packaged_release: bool,
) -> Option<String> {
    let raw = env_value?;
    if raw.trim().is_empty() {
        return None;
    }
    if !debug_build && packaged_release {
        return None;
    }
    let smoke_flag = argv.iter().any(|arg| arg == FAKE_NOTIFIER_FLAG);
    if is_packaged && !smoke_flag {
        return None;
    }
    if !Path::new(raw).is_absolute() || raw.contains('\0') {
        return None;
    }
    Some(raw.to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FakeNotificationRecordType {
    Show,
    Close,
    Click,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FakeNotificationRecord {
    #[serde(rename = "type")]
    pub record_type: FakeNotificationRecordType,
    pub id: u64,
    pub tag: String,
    pub title: String,
    pub body: String,
    pub url: String,
    pub silent: bool,
    pub icon: Option<String>,
}

fn take_listeners(
    listeners: &Mutex<Vec<Box<dyn Fn() + Send + Sync>>>,
) -> Vec<Box<dyn Fn() + Send + Sync>> {
    let mut guard = listeners.lock().unwrap();
    std::mem::take(&mut *guard)
}

struct FakeNotification {
    id: u64,
    options: NativeNotificationOptions,
    log_path: PathBuf,
    by_tag: Arc<Mutex<HashMap<String, Arc<FakeNotification>>>>,
    click_listeners: Mutex<Vec<Box<dyn Fn() + Send + Sync>>>,
    close_listeners: Mutex<Vec<Box<dyn Fn() + Send + Sync>>>,
    failed_listeners: Mutex<Vec<Box<dyn Fn() + Send + Sync>>>,
    shown: AtomicBool,
    closed: AtomicBool,
    clicked: AtomicBool,
    failed: AtomicBool,
}

impl FakeNotification {
    fn record(&self, record_type: FakeNotificationRecordType) {
        let entry = FakeNotificationRecord {
            record_type,
            id: self.id,
            tag: self.options.tag.clone(),
            title: self.options.title.clone(),
            body: self.options.body.clone(),
            url: self.options.url.clone(),
            silent: self.options.silent,
            icon: self.options.icon.clone(),
        };
        let Ok(line) = serde_json::to_string(&entry) else {
            return;
        };
        let mut open_options = OpenOptions::new();
        open_options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            open_options.mode(0o600);
        }
        if let Ok(mut file) = open_options.open(&self.log_path) {
            let _ = writeln!(file, "{line}");
        }
    }
}

impl NativeNotification for FakeNotification {
    fn on_click(&self, listener: Box<dyn Fn() + Send + Sync>) {
        self.click_listeners.lock().unwrap().push(listener);
    }

    fn on_close(&self, listener: Box<dyn Fn() + Send + Sync>) {
        self.close_listeners.lock().unwrap().push(listener);
    }

    fn on_failed(&self, listener: Box<dyn Fn() + Send + Sync>) {
        self.failed_listeners.lock().unwrap().push(listener);
    }

    fn show(&self) -> Result<(), String> {
        if self.shown.load(Ordering::SeqCst) || self.closed.load(Ordering::SeqCst) {
            return Ok(());
        }
        self.shown.store(true, Ordering::SeqCst);
        self.record(FakeNotificationRecordType::Show);
        Ok(())
    }

    fn close(&self) {
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        {
            let mut by_tag = self.by_tag.lock().unwrap();
            let matches_self = match by_tag.get(&self.options.tag) {
                Some(existing) => std::ptr::eq(existing.as_ref(), self),
                None => false,
            };
            if matches_self {
                by_tag.remove(&self.options.tag);
            }
        }
        self.record(FakeNotificationRecordType::Close);
        for listener in take_listeners(&self.close_listeners) {
            listener();
        }
    }
}

pub struct FakeNotificationBackend {
    log_path: PathBuf,
    next_id: AtomicU64,
    by_tag: Arc<Mutex<HashMap<String, Arc<FakeNotification>>>>,
}

impl FakeNotificationBackend {
    pub fn click(&self, tag: &str) -> bool {
        let Some(notification) = self.by_tag.lock().unwrap().get(tag).cloned() else {
            return false;
        };
        if !notification.shown.load(Ordering::SeqCst)
            || notification.closed.load(Ordering::SeqCst)
            || notification.clicked.load(Ordering::SeqCst)
            || notification.failed.load(Ordering::SeqCst)
        {
            return false;
        }
        notification.clicked.store(true, Ordering::SeqCst);
        notification.record(FakeNotificationRecordType::Click);
        for listener in take_listeners(&notification.click_listeners) {
            listener();
        }
        true
    }

    pub fn fail(&self, tag: &str) -> bool {
        let Some(notification) = self.by_tag.lock().unwrap().get(tag).cloned() else {
            return false;
        };
        if !notification.shown.load(Ordering::SeqCst)
            || notification.closed.load(Ordering::SeqCst)
            || notification.failed.load(Ordering::SeqCst)
        {
            return false;
        }
        notification.failed.store(true, Ordering::SeqCst);
        notification.record(FakeNotificationRecordType::Failed);
        for listener in take_listeners(&notification.failed_listeners) {
            listener();
        }
        true
    }
}

impl NotificationBackend for FakeNotificationBackend {
    fn is_supported(&self) -> bool {
        true
    }

    fn create(
        &self,
        options: NativeNotificationOptions,
    ) -> Result<Arc<dyn NativeNotification>, String> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst) + 1;
        let notification = Arc::new(FakeNotification {
            id,
            options,
            log_path: self.log_path.clone(),
            by_tag: self.by_tag.clone(),
            click_listeners: Mutex::new(Vec::new()),
            close_listeners: Mutex::new(Vec::new()),
            failed_listeners: Mutex::new(Vec::new()),
            shown: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            clicked: AtomicBool::new(false),
            failed: AtomicBool::new(false),
        });
        self.by_tag
            .lock()
            .unwrap()
            .insert(notification.options.tag.clone(), notification.clone());
        let handle: Arc<dyn NativeNotification> = notification;
        Ok(handle)
    }
}

pub fn create_fake_notification_backend(
    log_path: impl Into<PathBuf>,
) -> Result<Arc<FakeNotificationBackend>, String> {
    let log_path = log_path.into();
    if let Some(parent) = log_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    Ok(Arc::new(FakeNotificationBackend {
        log_path,
        next_id: AtomicU64::new(0),
        by_tag: Arc::new(Mutex::new(HashMap::new())),
    }))
}

struct LiveEntry {
    id: u64,
    tag: String,
    sender: String,
    origin: String,
    url: String,
    notification: Arc<dyn NativeNotification>,
}

struct Inner {
    deps: ConsoleNotificationDeps,
    live: Mutex<Vec<LiveEntry>>,
    rates: Mutex<HashMap<String, Vec<u64>>>,
    next_id: AtomicU64,
}

#[derive(Clone)]
pub struct ConsoleNotifications {
    inner: Arc<Inner>,
}

impl ConsoleNotifications {
    pub fn new(deps: ConsoleNotificationDeps) -> Self {
        Self {
            inner: Arc::new(Inner {
                deps,
                live: Mutex::new(Vec::new()),
                rates: Mutex::new(HashMap::new()),
                next_id: AtomicU64::new(1),
            }),
        }
    }

    pub fn is_supported(&self) -> bool {
        self.inner.deps.backend.is_supported()
    }

    pub fn notify(&self, sender: &str, input: &Value) -> bool {
        notify(&self.inner, sender, input)
    }

    pub fn drop_sender(&self, sender: &str) {
        drop_sender(&self.inner, sender);
    }
}

fn close_quietly(notification: &Arc<dyn NativeNotification>) {
    notification.close();
}

fn notify(inner: &Arc<Inner>, sender: &str, input: &Value) -> bool {
    let server_origin = (inner.deps.get_server_origin)();
    let Some(server) = parse_server_origin(server_origin.as_deref()) else {
        return false;
    };
    let Some(validated) = validate_notification_input(input, server_origin.as_deref()) else {
        return false;
    };
    let Some(sender_url) = (inner.deps.get_sender_url)(sender) else {
        drop_sender(inner, sender);
        return false;
    };
    if !url_matches_server_origin(&sender_url, &server.origin) {
        return false;
    }
    if !inner.deps.backend.is_supported() {
        return false;
    }
    if !inner.within_rate_limit(sender) {
        return false;
    }
    let options = NativeNotificationOptions {
        title: validated.title.clone(),
        body: validated.body.clone(),
        tag: validated.tag.clone(),
        url: validated.url.clone(),
        silent: validated.silent,
        icon: inner.deps.icon_path.clone(),
    };
    let Ok(notification) = inner.deps.backend.create(options) else {
        return false;
    };
    let entry_id = inner.next_id.fetch_add(1, Ordering::SeqCst);
    let entry = LiveEntry {
        id: entry_id,
        tag: validated.tag.clone(),
        sender: sender.to_string(),
        origin: server.origin.clone(),
        url: validated.url.clone(),
        notification: notification.clone(),
    };
    let previous = {
        let mut live = inner.live.lock().unwrap();
        let previous = remove_entry_by_tag(&mut live, &validated.tag);
        live.push(entry);
        previous
    };
    inner.evict_overflow();
    if let Some(previous) = previous {
        close_quietly(&previous.notification);
    }
    let weak = Arc::downgrade(inner);
    let click_tag = validated.tag.clone();
    notification.on_click(Box::new(move || {
        if let Some(inner) = weak.upgrade() {
            activate(&inner, &click_tag, entry_id);
        }
    }));
    let weak = Arc::downgrade(inner);
    let close_tag = validated.tag.clone();
    notification.on_close(Box::new(move || {
        if let Some(inner) = weak.upgrade() {
            remove_entry_by_id(&inner.live, &close_tag, entry_id);
        }
    }));
    let weak = Arc::downgrade(inner);
    let failed_tag = validated.tag.clone();
    notification.on_failed(Box::new(move || {
        if let Some(inner) = weak.upgrade()
            && let Some(entry) = remove_entry_by_id(&inner.live, &failed_tag, entry_id)
        {
            close_quietly(&entry.notification);
        }
    }));
    match notification.show() {
        Ok(()) => true,
        Err(_) => {
            remove_entry_by_id(&inner.live, &validated.tag, entry_id);
            close_quietly(&notification);
            false
        }
    }
}

fn remove_entry_by_tag(live: &mut Vec<LiveEntry>, tag: &str) -> Option<LiveEntry> {
    let position = live.iter().position(|entry| entry.tag == tag)?;
    Some(live.remove(position))
}

fn remove_entry_by_id(live: &Mutex<Vec<LiveEntry>>, tag: &str, id: u64) -> Option<LiveEntry> {
    let mut guard = live.lock().unwrap();
    let position = guard
        .iter()
        .position(|entry| entry.tag == tag && entry.id == id)?;
    Some(guard.remove(position))
}

fn activate(inner: &Inner, tag: &str, entry_id: u64) {
    let entry = {
        let mut live = inner.live.lock().unwrap();
        let position = live
            .iter()
            .position(|entry| entry.tag == tag && entry.id == entry_id);
        match position {
            Some(position) => live.remove(position),
            None => return,
        }
    };
    if !is_entry_current(inner, &entry) {
        close_quietly(&entry.notification);
        return;
    }
    (inner.deps.present_window)();
    match inner.deps.platform {
        NotificationPlatform::MacOs => (inner.deps.focus_app)(),
        NotificationPlatform::Windows => (inner.deps.flash_window)(),
        NotificationPlatform::Linux => {}
    }
    (inner.deps.send_activate)(&entry.sender, &entry.url);
}

fn is_entry_current(inner: &Inner, entry: &LiveEntry) -> bool {
    let configured = parse_server_origin((inner.deps.get_server_origin)().as_deref());
    let Some(configured) = configured else {
        return false;
    };
    if configured.origin != entry.origin {
        return false;
    }
    let Some(current_url) = (inner.deps.get_sender_url)(&entry.sender) else {
        return false;
    };
    url_matches_server_origin(&current_url, &entry.origin)
}

fn drop_sender(inner: &Inner, sender: &str) {
    let removed = {
        let mut live = inner.live.lock().unwrap();
        let mut removed = Vec::new();
        let mut index = 0;
        while index < live.len() {
            if live[index].sender == sender {
                removed.push(live.remove(index));
            } else {
                index += 1;
            }
        }
        removed
    };
    for entry in removed {
        close_quietly(&entry.notification);
    }
}

impl Inner {
    fn within_rate_limit(&self, sender: &str) -> bool {
        let now = (self.deps.now_ms)();
        let mut rates = self.rates.lock().unwrap();
        let history = rates.entry(sender.to_string()).or_default();
        history.retain(|time| now.saturating_sub(*time) < NOTIFICATION_RATE_WINDOW_MS);
        if history.len() >= NOTIFICATION_RATE_LIMIT {
            return false;
        }
        history.push(now);
        true
    }

    fn evict_overflow(&self) {
        let evicted = {
            let mut live = self.live.lock().unwrap();
            let mut evicted = Vec::new();
            while live.len() > MAX_LIVE_NOTIFICATIONS {
                evicted.push(live.remove(0));
            }
            evicted
        };
        for entry in evicted {
            close_quietly(&entry.notification);
        }
    }
}
