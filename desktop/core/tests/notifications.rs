use poph_desktop_tauri_core::notifications::{
    ConsoleNotificationDeps, ConsoleNotifications, FAKE_NOTIFIER_FLAG, MAX_LIVE_NOTIFICATIONS,
    NativeNotification, NativeNotificationOptions, NotificationBackend, NotificationPlatform,
    ValidatedNotification, create_fake_notification_backend, is_same_origin_notification_path,
    is_trusted_sender_url, resolve_fake_notifier_log_path, resolve_notification_icon,
    validate_notification_input,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const SERVER_ORIGIN: &str = "http://127.0.0.1:43123";
const BUNDLED_ICON: &str = "/app/resources/icons/icon.png";

struct TestNotification {
    options: NativeNotificationOptions,
    shown: AtomicBool,
    closed: AtomicBool,
    click_listeners: Mutex<Vec<Box<dyn Fn() + Send + Sync>>>,
    close_listeners: Mutex<Vec<Box<dyn Fn() + Send + Sync>>>,
    failed_listeners: Mutex<Vec<Box<dyn Fn() + Send + Sync>>>,
}

impl TestNotification {
    fn new(options: NativeNotificationOptions) -> Self {
        Self {
            options,
            shown: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            click_listeners: Mutex::new(Vec::new()),
            close_listeners: Mutex::new(Vec::new()),
            failed_listeners: Mutex::new(Vec::new()),
        }
    }

    fn options(&self) -> &NativeNotificationOptions {
        &self.options
    }

    fn is_shown(&self) -> bool {
        self.shown.load(Ordering::SeqCst)
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    fn click(&self) {
        let listeners = drain(&self.click_listeners);
        for listener in listeners {
            listener();
        }
    }

    fn emit_close(&self) {
        let listeners = drain(&self.close_listeners);
        for listener in listeners {
            listener();
        }
    }

    fn emit_failed(&self) {
        let listeners = drain(&self.failed_listeners);
        for listener in listeners {
            listener();
        }
    }
}

fn drain(listeners: &Mutex<Vec<Box<dyn Fn() + Send + Sync>>>) -> Vec<Box<dyn Fn() + Send + Sync>> {
    let mut guard = listeners.lock().unwrap();
    std::mem::take(&mut *guard)
}

impl NativeNotification for TestNotification {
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
        self.shown.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }
}

struct TestBackend {
    supported: bool,
    created: Arc<Mutex<Vec<Arc<TestNotification>>>>,
}

impl NotificationBackend for TestBackend {
    fn is_supported(&self) -> bool {
        self.supported
    }

    fn create(
        &self,
        options: NativeNotificationOptions,
    ) -> Result<Arc<dyn NativeNotification>, String> {
        let notification = Arc::new(TestNotification::new(options));
        self.created.lock().unwrap().push(notification.clone());
        let handle: Arc<dyn NativeNotification> = notification;
        Ok(handle)
    }
}

struct SetupOptions {
    supported: bool,
    server_origin: Option<String>,
    platform: NotificationPlatform,
    icon_path: Option<String>,
}

impl Default for SetupOptions {
    fn default() -> Self {
        Self {
            supported: true,
            server_origin: Some(SERVER_ORIGIN.to_string()),
            platform: NotificationPlatform::Linux,
            icon_path: Some(BUNDLED_ICON.to_string()),
        }
    }
}

struct Harness {
    notifications: ConsoleNotifications,
    created: Arc<Mutex<Vec<Arc<TestNotification>>>>,
    events: Arc<Mutex<Vec<String>>>,
    sent: Arc<Mutex<Vec<(String, String)>>>,
    sender_urls: Arc<Mutex<HashMap<String, Option<String>>>>,
    server_origin: Arc<Mutex<Option<String>>>,
    now: Arc<Mutex<u64>>,
}

impl Harness {
    fn notify(&self, sender: &str, input: &Value) -> bool {
        self.notifications.notify(sender, input)
    }

    fn created(&self) -> Vec<Arc<TestNotification>> {
        self.created.lock().unwrap().clone()
    }

    fn events(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }

    fn sent(&self) -> Vec<(String, String)> {
        self.sent.lock().unwrap().clone()
    }

    fn advance(&self, ms: u64) {
        *self.now.lock().unwrap() += ms;
    }

    fn set_server_origin(&self, origin: Option<&str>) {
        *self.server_origin.lock().unwrap() = origin.map(str::to_string);
    }

    fn with_sender(&self, name: &str, url: &str) -> String {
        self.sender_urls
            .lock()
            .unwrap()
            .insert(name.to_string(), Some(url.to_string()));
        name.to_string()
    }

    fn default_sender(&self, name: &str) -> String {
        self.with_sender(name, &format!("{SERVER_ORIGIN}/inbox"))
    }

    fn set_sender_url(&self, name: &str, url: Option<&str>) {
        self.sender_urls
            .lock()
            .unwrap()
            .insert(name.to_string(), url.map(str::to_string));
    }

    fn destroy(&self, name: &str) {
        self.set_sender_url(name, None);
        self.notifications.drop_sender(name);
    }
}

fn setup() -> Harness {
    setup_with(SetupOptions::default())
}

fn setup_with(options: SetupOptions) -> Harness {
    let created = Arc::new(Mutex::new(Vec::new()));
    let backend: Arc<dyn NotificationBackend> = Arc::new(TestBackend {
        supported: options.supported,
        created: created.clone(),
    });
    let events = Arc::new(Mutex::new(Vec::new()));
    let sent = Arc::new(Mutex::new(Vec::new()));
    let sender_urls = Arc::new(Mutex::new(HashMap::new()));
    let server_origin = Arc::new(Mutex::new(options.server_origin));
    let now = Arc::new(Mutex::new(1_000_000u64));
    let origin_read = server_origin.clone();
    let urls_read = sender_urls.clone();
    let present_events = events.clone();
    let focus_events = events.clone();
    let flash_events = events.clone();
    let sent_write = sent.clone();
    let now_read = now.clone();
    let notifications = ConsoleNotifications::new(ConsoleNotificationDeps {
        backend,
        get_server_origin: Box::new(move || origin_read.lock().unwrap().clone()),
        get_sender_url: Box::new(move |sender| {
            urls_read.lock().unwrap().get(sender).cloned().flatten()
        }),
        present_window: Box::new(move || {
            present_events.lock().unwrap().push("present".to_string())
        }),
        focus_app: Box::new(move || focus_events.lock().unwrap().push("focus".to_string())),
        flash_window: Box::new(move || flash_events.lock().unwrap().push("flash".to_string())),
        send_activate: Box::new(move |sender, path| {
            sent_write
                .lock()
                .unwrap()
                .push((sender.to_string(), path.to_string()));
        }),
        platform: options.platform,
        icon_path: options.icon_path,
        now_ms: Box::new(move || *now_read.lock().unwrap()),
    });
    Harness {
        notifications,
        created,
        events,
        sent,
        sender_urls,
        server_origin,
        now,
    }
}

fn valid_payload() -> Value {
    json!({
        "title": "New message",
        "body": "Support queue",
        "tag": "conversation:abc",
        "url": "/inbox/conversation/abc",
        "silent": false
    })
}

fn payload_with(mutate: impl FnOnce(&mut serde_json::Map<String, Value>)) -> Value {
    let mut value = valid_payload();
    mutate(value.as_object_mut().unwrap());
    value
}

#[test]
fn accepts_a_valid_payload_and_defaults_silent_to_false() {
    let expected = ValidatedNotification {
        title: "New message".to_string(),
        body: "Support queue".to_string(),
        tag: "conversation:abc".to_string(),
        url: "/inbox/conversation/abc".to_string(),
        silent: false,
    };
    assert_eq!(
        validate_notification_input(&valid_payload(), Some(SERVER_ORIGIN)),
        Some(expected.clone())
    );
    let without_silent = payload_with(|map| {
        map.remove("silent");
    });
    assert_eq!(
        validate_notification_input(&without_silent, Some(SERVER_ORIGIN)),
        Some(expected.clone())
    );
    let with_silent = payload_with(|map| {
        map.insert("silent".to_string(), json!(true));
    });
    assert_eq!(
        validate_notification_input(&with_silent, Some(SERVER_ORIGIN)).map(|value| value.silent),
        Some(true)
    );
}

#[test]
fn accepts_the_maximum_title_and_body_lengths() {
    let title = "t".repeat(120);
    let body = "b".repeat(240);
    let payload = payload_with(|map| {
        map.insert("title".to_string(), json!(title));
        map.insert("body".to_string(), json!(body));
    });
    let parsed = validate_notification_input(&payload, Some(SERVER_ORIGIN)).expect("valid payload");
    assert_eq!(parsed.title, title);
    assert_eq!(parsed.body, body);
}

#[test]
fn rejects_invalid_payloads() {
    let cases: Vec<(&str, Value)> = vec![
        ("null input", Value::Null),
        ("array input", json!([])),
        ("string input", json!("hello")),
        (
            "missing title",
            payload_with(|map| {
                map.remove("title");
            }),
        ),
        (
            "empty title",
            payload_with(|map| {
                map.insert("title".to_string(), json!(""));
            }),
        ),
        (
            "long title",
            payload_with(|map| {
                map.insert("title".to_string(), json!("t".repeat(121)));
            }),
        ),
        (
            "missing body",
            payload_with(|map| {
                map.remove("body");
            }),
        ),
        (
            "long body",
            payload_with(|map| {
                map.insert("body".to_string(), json!("b".repeat(241)));
            }),
        ),
        (
            "missing tag",
            payload_with(|map| {
                map.remove("tag");
            }),
        ),
        (
            "empty tag",
            payload_with(|map| {
                map.insert("tag".to_string(), json!(""));
            }),
        ),
        (
            "long tag",
            payload_with(|map| {
                map.insert("tag".to_string(), json!("a".repeat(65)));
            }),
        ),
        (
            "tag with space",
            payload_with(|map| {
                map.insert("tag".to_string(), json!("bad tag"));
            }),
        ),
        (
            "tag with slash",
            payload_with(|map| {
                map.insert("tag".to_string(), json!("bad/tag"));
            }),
        ),
        (
            "tag with dot",
            payload_with(|map| {
                map.insert("tag".to_string(), json!("bad.tag"));
            }),
        ),
        (
            "tag with newline",
            payload_with(|map| {
                map.insert("tag".to_string(), json!("tag\n"));
            }),
        ),
        (
            "missing url",
            payload_with(|map| {
                map.remove("url");
            }),
        ),
        (
            "empty url",
            payload_with(|map| {
                map.insert("url".to_string(), json!(""));
            }),
        ),
        (
            "url without slash",
            payload_with(|map| {
                map.insert("url".to_string(), json!("inbox"));
            }),
        ),
        (
            "protocol-relative url",
            payload_with(|map| {
                map.insert("url".to_string(), json!("//evil.example/inbox"));
            }),
        ),
        (
            "http url",
            payload_with(|map| {
                map.insert("url".to_string(), json!("http://127.0.0.1:43123/inbox"));
            }),
        ),
        (
            "https url",
            payload_with(|map| {
                map.insert("url".to_string(), json!("https://127.0.0.1:43123/inbox"));
            }),
        ),
        (
            "javascript url",
            payload_with(|map| {
                map.insert("url".to_string(), json!("javascript:alert(1)"));
            }),
        ),
        (
            "backslash url",
            payload_with(|map| {
                map.insert("url".to_string(), json!("/\\evil.example"));
            }),
        ),
        (
            "control url",
            payload_with(|map| {
                map.insert("url".to_string(), json!("/inbox\nnext"));
            }),
        ),
        (
            "long url",
            payload_with(|map| {
                map.insert("url".to_string(), json!(format!("/{}", "a".repeat(2048))));
            }),
        ),
        (
            "non-boolean silent",
            payload_with(|map| {
                map.insert("silent".to_string(), json!("yes"));
            }),
        ),
    ];
    for (name, input) in cases {
        assert!(
            validate_notification_input(&input, Some(SERVER_ORIGIN)).is_none(),
            "expected rejection for {name}"
        );
    }
}

#[test]
fn rejects_every_url_when_no_server_origin_is_configured() {
    assert!(validate_notification_input(&valid_payload(), None).is_none());
    assert!(validate_notification_input(&valid_payload(), Some("not an origin")).is_none());
    assert!(validate_notification_input(&valid_payload(), Some("app://local")).is_none());
    assert!(
        validate_notification_input(&valid_payload(), Some("http://127.0.0.1:43123/")).is_none()
    );
}

#[test]
fn checks_same_origin_paths() {
    assert!(is_same_origin_notification_path("/", Some(SERVER_ORIGIN)));
    assert!(is_same_origin_notification_path(
        "/inbox?x=1#y",
        Some(SERVER_ORIGIN)
    ));
    assert!(!is_same_origin_notification_path(
        "//evil.example",
        Some(SERVER_ORIGIN)
    ));
    assert!(!is_same_origin_notification_path(
        "http://127.0.0.1:43123/inbox",
        Some(SERVER_ORIGIN)
    ));
}

#[test]
fn accepts_sender_urls_on_the_configured_server_origin() {
    assert!(is_trusted_sender_url(
        &format!("{SERVER_ORIGIN}/inbox"),
        Some(SERVER_ORIGIN)
    ));
    assert!(is_trusted_sender_url(
        &format!("{SERVER_ORIGIN}/login?x=1"),
        Some(SERVER_ORIGIN)
    ));
}

#[test]
fn rejects_untrusted_sender_urls() {
    assert!(!is_trusted_sender_url(
        &format!("{SERVER_ORIGIN}/inbox"),
        None
    ));
    assert!(!is_trusted_sender_url(
        &format!("{SERVER_ORIGIN}/inbox"),
        Some("http://127.0.0.1:43124")
    ));
    assert!(!is_trusted_sender_url(
        "https://evil.example/inbox",
        Some(SERVER_ORIGIN)
    ));
    assert!(!is_trusted_sender_url(
        "http://user:pass@127.0.0.1:43123/inbox",
        Some(SERVER_ORIGIN)
    ));
    assert!(!is_trusted_sender_url(
        "https://user:pass@127.0.0.1:43123/inbox",
        Some(SERVER_ORIGIN)
    ));
    assert!(!is_trusted_sender_url(
        "app://local/connect.html",
        Some(SERVER_ORIGIN)
    ));
    assert!(!is_trusted_sender_url("", Some(SERVER_ORIGIN)));
}

#[test]
fn is_supported_reports_the_backend_value() {
    let supported = setup();
    assert!(supported.notifications.is_supported());
    let unsupported = setup_with(SetupOptions {
        supported: false,
        ..Default::default()
    });
    assert!(!unsupported.notifications.is_supported());
}

#[test]
fn rejects_untrusted_senders() {
    let harness = setup();
    let evil = harness.with_sender("evil", "https://evil.example/inbox");
    assert!(!harness.notify(&evil, &valid_payload()));
    assert!(!harness.notify("missing", &valid_payload()));
    assert!(harness.created().is_empty());
    let no_origin = setup_with(SetupOptions {
        server_origin: None,
        ..Default::default()
    });
    let sender = no_origin.default_sender("main");
    assert!(!no_origin.notify(&sender, &valid_payload()));
    assert!(no_origin.created().is_empty());
}

#[test]
fn shows_a_valid_notification_with_the_bundled_icon_and_ignores_payload_icons() {
    let harness = setup();
    let sender = harness.default_sender("main");
    let payload = payload_with(|map| {
        map.insert("icon".to_string(), json!("https://evil.example/icon.png"));
    });
    assert!(harness.notify(&sender, &payload));
    let created = harness.created();
    assert_eq!(created.len(), 1);
    assert_eq!(
        created[0].options(),
        &NativeNotificationOptions {
            title: "New message".to_string(),
            body: "Support queue".to_string(),
            tag: "conversation:abc".to_string(),
            url: "/inbox/conversation/abc".to_string(),
            silent: false,
            icon: Some(BUNDLED_ICON.to_string()),
        }
    );
    assert!(created[0].is_shown());
    assert!(harness.events().is_empty());
}

#[test]
fn omits_the_icon_when_no_bundled_product_icon_is_configured() {
    let harness = setup_with(SetupOptions {
        icon_path: None,
        ..Default::default()
    });
    let sender = harness.default_sender("main");
    assert!(harness.notify(&sender, &valid_payload()));
    let created = harness.created();
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].options().icon, None);
}

#[test]
fn returns_false_and_creates_nothing_for_invalid_payloads() {
    let harness = setup();
    let sender = harness.default_sender("main");
    let bad_inputs = vec![
        payload_with(|map| {
            map.insert("title".to_string(), json!("t".repeat(121)));
        }),
        payload_with(|map| {
            map.insert("body".to_string(), json!("b".repeat(241)));
        }),
        payload_with(|map| {
            map.insert("tag".to_string(), json!("bad tag"));
        }),
        payload_with(|map| {
            map.insert("tag".to_string(), json!("a".repeat(65)));
        }),
        payload_with(|map| {
            map.insert("url".to_string(), json!("//evil.example/inbox"));
        }),
        payload_with(|map| {
            map.insert("url".to_string(), json!("http://127.0.0.1:43123/inbox"));
        }),
        payload_with(|map| {
            map.insert("url".to_string(), json!("javascript:alert(1)"));
        }),
        Value::Null,
    ];
    for input in bad_inputs {
        assert!(!harness.notify(&sender, &input));
    }
    assert!(harness.created().is_empty());
}

#[test]
fn returns_false_when_the_backend_is_unsupported() {
    let harness = setup_with(SetupOptions {
        supported: false,
        ..Default::default()
    });
    let sender = harness.default_sender("main");
    assert!(!harness.notify(&sender, &valid_payload()));
    assert!(harness.created().is_empty());
}

#[test]
fn rate_limits_at_ten_notifications_per_ten_seconds_per_sender() {
    let harness = setup();
    let first = harness.default_sender("first");
    let second = harness.default_sender("second");
    for index in 0..10 {
        let payload = payload_with(|map| {
            map.insert("tag".to_string(), json!(format!("conversation:{index}")));
        });
        assert!(harness.notify(&first, &payload));
    }
    assert_eq!(harness.created().len(), 10);
    let over = payload_with(|map| {
        map.insert("tag".to_string(), json!("conversation:over"));
    });
    assert!(!harness.notify(&first, &over));
    assert_eq!(harness.created().len(), 10);
    let other = payload_with(|map| {
        map.insert("tag".to_string(), json!("conversation:other"));
    });
    assert!(harness.notify(&second, &other));
    harness.advance(9_999);
    let still_over = payload_with(|map| {
        map.insert("tag".to_string(), json!("conversation:still-over"));
    });
    assert!(!harness.notify(&first, &still_over));
    harness.advance(1);
    let recovered = payload_with(|map| {
        map.insert("tag".to_string(), json!("conversation:recovered"));
    });
    assert!(harness.notify(&first, &recovered));
}

#[test]
fn replaces_the_live_notification_for_the_same_tag() {
    let harness = setup();
    let source = harness.default_sender("source");
    let first = payload_with(|map| {
        map.insert("title".to_string(), json!("First"));
    });
    assert!(harness.notify(&source, &first));
    let second = payload_with(|map| {
        map.insert("title".to_string(), json!("Second"));
        map.insert("url".to_string(), json!("/inbox/2"));
    });
    assert!(harness.notify(&source, &second));
    let created = harness.created();
    assert_eq!(created.len(), 2);
    assert!(created[0].is_closed());
    assert!(!created[1].is_closed());
    created[0].click();
    assert!(harness.sent().is_empty());
    created[1].click();
    assert_eq!(harness.sent(), vec![(source, "/inbox/2".to_string())]);
}

#[test]
fn sends_activate_only_to_the_notification_sender() {
    let harness = setup();
    let first = harness.default_sender("first");
    let second = harness.default_sender("second");
    let first_payload = payload_with(|map| {
        map.insert("tag".to_string(), json!("conversation:a"));
        map.insert("url".to_string(), json!("/inbox/a"));
    });
    let second_payload = payload_with(|map| {
        map.insert("tag".to_string(), json!("conversation:b"));
        map.insert("url".to_string(), json!("/inbox/b"));
    });
    assert!(harness.notify(&first, &first_payload));
    assert!(harness.notify(&second, &second_payload));
    let created = harness.created();
    assert_eq!(created.len(), 2);
    created[0].click();
    assert_eq!(
        harness.sent(),
        vec![(first.clone(), "/inbox/a".to_string())]
    );
    created[1].click();
    assert_eq!(
        harness.sent(),
        vec![
            (first, "/inbox/a".to_string()),
            (second, "/inbox/b".to_string()),
        ]
    );
}

struct ClickState {
    harness: Harness,
    first: String,
    second: String,
}

fn trigger_click(options: SetupOptions) -> ClickState {
    let harness = setup_with(options);
    let first = harness.default_sender("first");
    let second = harness.default_sender("second");
    let first_payload = payload_with(|map| {
        map.insert("tag".to_string(), json!("conversation:a"));
        map.insert("url".to_string(), json!("/inbox/a"));
    });
    let second_payload = payload_with(|map| {
        map.insert("tag".to_string(), json!("conversation:b"));
        map.insert("url".to_string(), json!("/inbox/b"));
    });
    assert!(harness.notify(&first, &first_payload));
    assert!(harness.notify(&second, &second_payload));
    ClickState {
        harness,
        first,
        second,
    }
}

#[test]
fn presents_the_window_and_sends_the_path_to_the_sender_only() {
    let state = trigger_click(SetupOptions::default());
    let created = state.harness.created();
    created[0].click();
    assert_eq!(state.harness.events(), vec!["present".to_string()]);
    assert_eq!(
        state.harness.sent(),
        vec![(state.first.clone(), "/inbox/a".to_string())]
    );
    assert!(
        state
            .harness
            .sent()
            .iter()
            .all(|(sender, _)| sender != &state.second)
    );
}

#[test]
fn ignores_clicks_from_a_replaced_notification() {
    let state = trigger_click(SetupOptions::default());
    let replacement = payload_with(|map| {
        map.insert("tag".to_string(), json!("conversation:a"));
        map.insert("url".to_string(), json!("/inbox/a2"));
    });
    assert!(state.harness.notify(&state.first, &replacement));
    let created = state.harness.created();
    assert_eq!(created.len(), 3);
    created[0].click();
    assert!(state.harness.sent().is_empty());
    created[2].click();
    assert_eq!(
        state.harness.sent(),
        vec![(state.first.clone(), "/inbox/a2".to_string())]
    );
}

#[test]
fn focuses_the_app_on_macos_and_flashes_the_window_on_windows() {
    let mac = trigger_click(SetupOptions {
        platform: NotificationPlatform::MacOs,
        ..Default::default()
    });
    mac.harness.created()[0].click();
    assert_eq!(
        mac.harness.events(),
        vec!["present".to_string(), "focus".to_string()]
    );
    let windows = trigger_click(SetupOptions {
        platform: NotificationPlatform::Windows,
        ..Default::default()
    });
    windows.harness.created()[0].click();
    assert_eq!(
        windows.harness.events(),
        vec!["present".to_string(), "flash".to_string()]
    );
}

#[test]
fn click_activates_macos_and_windows_with_the_conversation_path() {
    for platform in [NotificationPlatform::MacOs, NotificationPlatform::Windows] {
        let state = trigger_click(SetupOptions {
            platform,
            ..Default::default()
        });
        state.harness.created()[0].click();
        assert_eq!(
            state.harness.sent(),
            vec![(state.first.clone(), "/inbox/a".to_string())]
        );
        let expected = if platform == NotificationPlatform::MacOs {
            vec!["present".to_string(), "focus".to_string()]
        } else {
            vec!["present".to_string(), "flash".to_string()]
        };
        assert_eq!(state.harness.events(), expected);
    }
}

#[test]
fn skips_activate_when_the_sender_was_destroyed() {
    let state = trigger_click(SetupOptions::default());
    state.harness.set_sender_url(&state.first, None);
    state.harness.created()[0].click();
    assert!(state.harness.events().is_empty());
    assert!(state.harness.sent().is_empty());
}

#[test]
fn discards_activation_after_the_webview_navigates_to_another_origin() {
    let state = trigger_click(SetupOptions::default());
    state
        .harness
        .set_sender_url(&state.first, Some("https://login.example/inbox"));
    let created = state.harness.created();
    created[0].click();
    assert!(state.harness.events().is_empty());
    assert!(state.harness.sent().is_empty());
    assert!(created[0].is_closed());
}

#[test]
fn discards_activation_when_the_configured_server_origin_changes() {
    let state = trigger_click(SetupOptions::default());
    state
        .harness
        .set_server_origin(Some("https://other.example"));
    state.harness.created()[0].click();
    assert!(state.harness.events().is_empty());
    assert!(state.harness.sent().is_empty());
}

#[test]
fn activates_after_same_origin_navigation() {
    let state = trigger_click(SetupOptions::default());
    state
        .harness
        .set_sender_url(&state.first, Some(&format!("{SERVER_ORIGIN}/other")));
    state.harness.created()[0].click();
    assert_eq!(state.harness.events(), vec!["present".to_string()]);
    assert_eq!(
        state.harness.sent(),
        vec![(state.first.clone(), "/inbox/a".to_string())]
    );
}

#[test]
fn ignores_late_close_failed_and_click_callbacks_from_a_replaced_notification() {
    let harness = setup();
    let source = harness.default_sender("source");
    let first = payload_with(|map| {
        map.insert("tag".to_string(), json!("conversation:late"));
        map.insert("url".to_string(), json!("/inbox/one"));
    });
    let second = payload_with(|map| {
        map.insert("tag".to_string(), json!("conversation:late"));
        map.insert("url".to_string(), json!("/inbox/two"));
    });
    assert!(harness.notify(&source, &first));
    assert!(harness.notify(&source, &second));
    let created = harness.created();
    assert_eq!(created.len(), 2);
    created[0].emit_close();
    created[0].emit_failed();
    created[0].click();
    assert!(harness.sent().is_empty());
    assert!(harness.events().is_empty());
    created[1].click();
    assert_eq!(harness.sent(), vec![(source, "/inbox/two".to_string())]);
}

#[test]
fn drops_and_closes_a_notification_when_the_failed_event_fires() {
    let harness = setup();
    let source = harness.default_sender("source");
    let payload = payload_with(|map| {
        map.insert("tag".to_string(), json!("conversation:failed"));
    });
    assert!(harness.notify(&source, &payload));
    let created = harness.created();
    assert_eq!(created.len(), 1);
    created[0].emit_failed();
    assert!(created[0].is_closed());
    created[0].click();
    assert!(harness.events().is_empty());
    assert!(harness.sent().is_empty());
}

#[test]
fn bounds_never_closed_notifications_and_closes_evicted_entries() {
    let harness = setup();
    let source = harness.default_sender("source");
    let total = MAX_LIVE_NOTIFICATIONS + 3;
    for index in 0..total {
        harness.advance(10_000);
        let payload = payload_with(|map| {
            map.insert(
                "tag".to_string(),
                json!(format!("conversation:many-{index}")),
            );
            map.insert("url".to_string(), json!(format!("/inbox/many-{index}")));
        });
        assert!(harness.notify(&source, &payload));
    }
    let created = harness.created();
    assert_eq!(created.len(), total);
    assert_eq!(
        created.iter().filter(|entry| !entry.is_closed()).count(),
        MAX_LIVE_NOTIFICATIONS
    );
    for entry in created.iter().take(3) {
        assert!(entry.is_closed());
    }
    created[0].click();
    assert!(harness.sent().is_empty());
    created[total - 1].click();
    assert_eq!(
        harness.sent(),
        vec![(source, format!("/inbox/many-{}", total - 1),)]
    );
}

#[test]
fn releases_retained_notifications_when_the_sender_is_destroyed() {
    let harness = setup();
    let first = harness.default_sender("first");
    let second = harness.default_sender("second");
    let first_a = payload_with(|map| {
        map.insert("tag".to_string(), json!("conversation:first-a"));
        map.insert("url".to_string(), json!("/inbox/first-a"));
    });
    let first_b = payload_with(|map| {
        map.insert("tag".to_string(), json!("conversation:first-b"));
        map.insert("url".to_string(), json!("/inbox/first-b"));
    });
    let second_payload = payload_with(|map| {
        map.insert("tag".to_string(), json!("conversation:second"));
        map.insert("url".to_string(), json!("/inbox/second"));
    });
    assert!(harness.notify(&first, &first_a));
    assert!(harness.notify(&first, &first_b));
    assert!(harness.notify(&second, &second_payload));
    let created = harness.created();
    assert_eq!(created.len(), 3);
    harness.destroy(&first);
    assert!(created[0].is_closed());
    assert!(created[1].is_closed());
    assert!(!created[2].is_closed());
    created[0].click();
    assert!(harness.sent().is_empty());
    assert!(harness.events().is_empty());
    created[2].click();
    assert_eq!(harness.events(), vec!["present".to_string()]);
    assert_eq!(harness.sent(), vec![(second, "/inbox/second".to_string())]);
}

#[test]
fn fake_notifier_guard_requires_the_env_var_and_an_allowed_build() {
    let log_path = std::env::temp_dir()
        .join("poph-smoke")
        .join("notifier.log")
        .to_string_lossy()
        .into_owned();
    let log_path = log_path.as_str();
    assert_eq!(
        resolve_fake_notifier_log_path(None, false, &[], true, false),
        None
    );
    assert_eq!(
        resolve_fake_notifier_log_path(Some(""), false, &[], true, false),
        None
    );
    assert_eq!(
        resolve_fake_notifier_log_path(Some("   "), false, &[], true, false),
        None
    );
    assert_eq!(
        resolve_fake_notifier_log_path(Some("relative.log"), false, &[], true, false),
        None
    );
    assert_eq!(
        resolve_fake_notifier_log_path(Some(log_path), false, &[], true, false),
        Some(log_path.to_string())
    );
    assert_eq!(
        resolve_fake_notifier_log_path(Some(log_path), true, &[], true, false),
        None
    );
    let with_flag = vec![FAKE_NOTIFIER_FLAG.to_string()];
    assert_eq!(
        resolve_fake_notifier_log_path(Some(log_path), true, &with_flag, true, false),
        Some(log_path.to_string())
    );
    assert_eq!(
        resolve_fake_notifier_log_path(Some(log_path), false, &[], false, false),
        Some(log_path.to_string())
    );
    assert_eq!(
        resolve_fake_notifier_log_path(Some(log_path), true, &with_flag, false, false),
        Some(log_path.to_string())
    );
    assert_eq!(
        resolve_fake_notifier_log_path(Some(log_path), false, &[], false, true),
        None
    );
    assert_eq!(
        resolve_fake_notifier_log_path(Some(log_path), true, &with_flag, false, true),
        None
    );
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let serial = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "poph-tauri-notifications-{label}-{}-{serial}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("temp dir");
    dir
}

#[test]
fn records_show_click_close_and_failed_events_and_simulates_clicks() {
    let root = temp_dir("fake-backend");
    let log_path = root.join("notifier.log");
    let backend = create_fake_notification_backend(&log_path).expect("fake backend");
    assert!(backend.is_supported());
    assert!(!backend.click("conversation:1"));
    let options = NativeNotificationOptions {
        title: "Hello".to_string(),
        body: "Queue".to_string(),
        tag: "conversation:1".to_string(),
        url: "/inbox/1".to_string(),
        silent: true,
        icon: Some(BUNDLED_ICON.to_string()),
    };
    let notification = backend.create(options).expect("create");
    let clicks = Arc::new(Mutex::new(Vec::new()));
    let clicks_clone = clicks.clone();
    notification.on_click(Box::new(move || {
        clicks_clone.lock().unwrap().push(1);
    }));
    notification.show().expect("show");
    assert!(backend.click("conversation:1"));
    assert!(!backend.click("conversation:1"));
    assert_eq!(*clicks.lock().unwrap(), vec![1]);
    notification.close();
    let failed = backend
        .create(NativeNotificationOptions {
            title: "Failed".to_string(),
            body: "Queue".to_string(),
            tag: "conversation:2".to_string(),
            url: "/inbox/2".to_string(),
            silent: false,
            icon: None,
        })
        .expect("create");
    failed.show().expect("show");
    assert!(backend.fail("conversation:2"));
    assert!(!backend.fail("conversation:2"));
    assert!(!backend.click("conversation:2"));
    let text = fs::read_to_string(&log_path).expect("read log");
    let records: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).expect("json line"))
        .collect();
    let types: Vec<&str> = records
        .iter()
        .map(|record| record["type"].as_str().expect("type"))
        .collect();
    assert_eq!(types, vec!["show", "click", "close", "show", "failed"]);
    assert_eq!(records[0]["tag"], "conversation:1");
    assert_eq!(records[0]["title"], "Hello");
    assert_eq!(records[0]["body"], "Queue");
    assert_eq!(records[0]["url"], "/inbox/1");
    assert_eq!(records[0]["silent"], true);
    assert_eq!(records[0]["icon"], BUNDLED_ICON);
    assert_eq!(records[0]["id"], 1);
    assert_eq!(records[3]["tag"], "conversation:2");
    assert!(records[3].get("icon").is_some_and(Value::is_null));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn resolves_the_bundled_product_icon_only() {
    let root = temp_dir("icon");
    assert_eq!(resolve_notification_icon(&root), None);
    let icons = root.join("icons");
    fs::create_dir_all(&icons).expect("icons dir");
    assert_eq!(resolve_notification_icon(&root), None);
    fs::write(icons.join("icon.png"), b"").expect("write icon");
    assert_eq!(resolve_notification_icon(&root), None);
    fs::write(icons.join("icon.png"), b"png-bytes").expect("write icon");
    let expected = icons.join("icon.png");
    assert_eq!(
        resolve_notification_icon(&root),
        expected.to_str().map(str::to_string)
    );
    fs::write(icons.join("icon.png"), vec![0u8; 2 * 1024 * 1024 + 1]).expect("write icon");
    assert_eq!(resolve_notification_icon(&root), None);
    let _ = fs::remove_dir_all(&root);
}
