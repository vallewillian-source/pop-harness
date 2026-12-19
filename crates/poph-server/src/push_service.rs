use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use futures::StreamExt;
use poph_store::{PushTarget, Store, StoreError};
use poph_types::{ConversationId, OrgId, Sensitive};
use ring::aead;
use ring::agreement;
use ring::hkdf;
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{self, EcdsaKeyPair};
use serde_json::{Value, json};
use tokio::task::JoinHandle;

use crate::ServerState;
use crate::notification_rules::{decide, test_notification};

pub const ENV_PRIVATE_KEY: &str = "POPH_VAPID_PRIVATE_KEY";
pub const ENV_PUBLIC_KEY: &str = "POPH_VAPID_PUBLIC_KEY";
pub const ENV_SUBJECT: &str = "POPH_VAPID_SUBJECT";

pub const DEFAULT_TTL_SECONDS: u32 = 3600;
const INTERVAL: Duration = Duration::from_secs(1);
const LIMIT_EVENTS: u32 = poph_store::LIMIT_PUSH_EVENTS;
const MAX_IN_FLIGHT: usize = 8;
const MAX_TOPIC_LENGTH: usize = 32;
const RECORD_SIZE: u32 = 4096;
const VAPID_LIFETIME_SECONDS: u64 = 60 * 60;
const TEST_INTERVAL: Duration = Duration::from_secs(10);

#[derive(Debug, thiserror::Error)]
pub enum PushError {
    #[error("Web Push is not configured")]
    Disabled,
    #[error("invalid Web Push configuration: {0}")]
    Config(String),
    #[error("invalid Web Push subscription: {0}")]
    Subscription(String),
    #[error("Web Push cryptography failed: {0}")]
    Crypto(String),
    #[error("the push service answered {0}")]
    Rejected(u16),
    #[error("the push subscription is gone")]
    Expired(u16),
    #[error("the push service could not be reached: {0}")]
    Transport(String),
    #[error("store: {0}")]
    Store(#[from] StoreError),
}

pub struct PushSettings {
    pub private_key: Sensitive<String>,
    pub public_key: String,
    pub subject: String,
    pub ttl_seconds: u32,
}

impl std::fmt::Debug for PushSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PushSettings")
            .field("private_key", &self.private_key)
            .field("public_key", &self.public_key)
            .field("subject", &self.subject)
            .field("ttl_seconds", &self.ttl_seconds)
            .finish()
    }
}

impl PushSettings {
    pub fn from_environment() -> Result<Option<Self>, PushError> {
        let private = environment(ENV_PRIVATE_KEY);
        let public = environment(ENV_PUBLIC_KEY);
        let subject = environment(ENV_SUBJECT);
        match (private, public, subject) {
            (None, None, None) => Ok(None),
            (Some(private_key), Some(public_key), Some(subject)) => Ok(Some(Self {
                private_key: Sensitive::new(private_key),
                public_key,
                subject,
                ttl_seconds: DEFAULT_TTL_SECONDS,
            })),
            _ => Err(PushError::Config(format!(
                "{ENV_PRIVATE_KEY}, {ENV_PUBLIC_KEY} and {ENV_SUBJECT} must be set together"
            ))),
        }
    }
}

fn environment(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

pub struct PushService {
    settings: PushSettings,
    client: reqwest::Client,
    key_pair: EcdsaKeyPair,
    random: SystemRandom,
    public_key: String,
    test_limits: Mutex<HashMap<(OrgId, String), Instant>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DispatchReport {
    pub cursor: u64,
    pub delivered: usize,
    pub failed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestPushResult {
    pub delivered: bool,
    pub status: Option<u16>,
    pub reason: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TestPushOutcome {
    Result(TestPushResult),
    RateLimited,
}

impl std::fmt::Debug for PushService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PushService")
            .field("settings", &self.settings)
            .finish()
    }
}

struct DeliveryJob {
    event_seq: u64,
    org_id: OrgId,
    topic: String,
    target: PushTarget,
    notification: Value,
}

impl PushService {
    pub fn new(settings: PushSettings) -> Result<Self, PushError> {
        let random = SystemRandom::new();
        let private = decode(settings.private_key.expose(), "private key")?;
        if private.len() != 32 {
            return Err(PushError::Config(
                "the VAPID private key must have 32 bytes".to_owned(),
            ));
        }
        let public = decode(&settings.public_key, "public key")?;
        if public.len() != 65 || public[0] != 0x04 {
            return Err(PushError::Config(
                "the VAPID public key must be an uncompressed P-256 point".to_owned(),
            ));
        }
        let key_pair = EcdsaKeyPair::from_private_key_and_public_key(
            &signature::ECDSA_P256_SHA256_FIXED_SIGNING,
            &private,
            &public,
            &random,
        )
        .map_err(|error| PushError::Config(format!("the VAPID key pair is invalid: {error}")))?;
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|error| PushError::Config(error.to_string()))?;
        Ok(Self {
            settings,
            client,
            key_pair,
            random,
            public_key: URL_SAFE_NO_PAD.encode(&public),
            test_limits: Mutex::new(HashMap::new()),
        })
    }

    pub fn public_key(&self) -> &str {
        &self.public_key
    }

    pub fn settings(&self) -> &PushSettings {
        &self.settings
    }

    pub async fn process_pending(
        &self,
        store: &Store,
        after: u64,
        limit: u32,
    ) -> Result<DispatchReport, PushError> {
        let events = store
            .push_subscriptions()
            .pending_events(after, limit.min(LIMIT_EVENTS))?;
        let mut report = DispatchReport {
            cursor: after,
            delivered: 0,
            failed: 0,
        };
        let mut groups: Vec<Vec<DeliveryJob>> = Vec::new();
        let mut endpoint_groups: HashMap<String, usize> = HashMap::new();
        for event in events {
            report.cursor = report.cursor.max(event.seq);
            let Some(conversation) = event.conversation_id else {
                continue;
            };
            let payload = serde_json::from_str::<Value>(&event.payload).unwrap_or(Value::Null);
            let targets = match store
                .push_subscriptions()
                .targets(event.org_id, conversation)
            {
                Ok(targets) => targets,
                Err(error) => {
                    log_event_store_failure(event.seq, &error);
                    continue;
                }
            };
            let topic = conversation_topic(conversation);
            for target in targets {
                let Some(notification) = decide(&event, &payload, &target) else {
                    continue;
                };
                let index = match endpoint_groups.get(&target.subscription.endpoint) {
                    Some(index) => *index,
                    None => {
                        let index = groups.len();
                        endpoint_groups.insert(target.subscription.endpoint.clone(), index);
                        groups.push(Vec::new());
                        index
                    }
                };
                groups[index].push(DeliveryJob {
                    event_seq: event.seq,
                    org_id: event.org_id,
                    topic: topic.clone(),
                    target,
                    notification,
                });
            }
        }
        let deliveries = futures::stream::iter(groups.into_iter().map(|group| {
            futures::stream::iter(group)
                .then(|job| async move {
                    let result = self
                        .deliver(&job.target, &job.notification, &job.topic)
                        .await;
                    (job, result)
                })
                .boxed()
        }))
        .flatten_unordered(MAX_IN_FLIGHT);
        futures::pin_mut!(deliveries);
        while let Some((job, result)) = deliveries.next().await {
            match result {
                Ok(_) => report.delivered += 1,
                Err(PushError::Expired(_)) => {
                    report.failed += 1;
                    if let Err(error) = store
                        .push_subscriptions()
                        .remove_endpoint(job.org_id, &job.target.subscription.endpoint)
                    {
                        log_target_store_failure(job.event_seq, "prune", &job.target, &error);
                    }
                }
                Err(error) => {
                    report.failed += 1;
                    log_delivery_failure(job.event_seq, &job.target, &error);
                }
            }
        }
        Ok(report)
    }

    pub async fn send_test(
        &self,
        store: &Store,
        org: OrgId,
        actor: &str,
        endpoint: &str,
    ) -> Result<TestPushOutcome, PushError> {
        let Some(subscription) = store
            .push_subscriptions()
            .find_for_actor_by_endpoint(org, actor, endpoint)?
        else {
            return Ok(TestPushOutcome::Result(TestPushResult {
                delivered: false,
                status: None,
                reason: "not_registered",
            }));
        };
        let key = (org, actor.to_owned());
        let now = Instant::now();
        {
            let mut limits = self
                .test_limits
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            limits.retain(|_, at| now.duration_since(*at) < TEST_INTERVAL);
            if limits.contains_key(&key) {
                return Ok(TestPushOutcome::RateLimited);
            }
            limits.insert(key, now);
        }
        let target = PushTarget {
            subscription,
            channel: String::new(),
            department: None,
            assignee_id: None,
        };
        let payload = test_notification(org);
        let host = push_host(&target.subscription.endpoint);
        match self.deliver(&target, &payload, "test").await {
            Ok(status) => Ok(TestPushOutcome::Result(TestPushResult {
                delivered: true,
                status: Some(status),
                reason: "ok",
            })),
            Err(PushError::Expired(status)) => {
                if let Err(error) = store
                    .push_subscriptions()
                    .remove_for_actor_by_endpoint(org, actor, endpoint)
                {
                    tracing::warn!(
                        target: "poph_server::push",
                        status = u64::from(status),
                        host = %host,
                        reason = %"store",
                        error = %error,
                        "Web Push test subscription prune failed"
                    );
                }
                Ok(TestPushOutcome::Result(TestPushResult {
                    delivered: false,
                    status: Some(status),
                    reason: "expired",
                }))
            }
            Err(error) => {
                let (status, reason) = test_failure(&error);
                log_test_failure(&host, status, reason, &error);
                Ok(TestPushOutcome::Result(TestPushResult {
                    delivered: false,
                    status,
                    reason,
                }))
            }
        }
    }

    async fn deliver(
        &self,
        target: &PushTarget,
        notification: &Value,
        topic: &str,
    ) -> Result<u16, PushError> {
        let payload = serde_json::to_vec(notification)
            .map_err(|error| PushError::Crypto(error.to_string()))?;
        let body = encrypt(
            &target.subscription.p256dh,
            &target.subscription.auth,
            &payload,
        )?;
        let token = self.vapid_token(&target.subscription.endpoint)?;
        let response = self
            .client
            .post(&target.subscription.endpoint)
            .header("TTL", self.settings.ttl_seconds.to_string())
            .header("Content-Encoding", "aes128gcm")
            .header("Content-Type", "application/octet-stream")
            .header("Urgency", "high")
            .header("Topic", topic)
            .header(
                "Authorization",
                format!("vapid t={token}, k={}", self.public_key),
            )
            .body(body)
            .send()
            .await
            .map_err(transport_error)?;
        let status = response.status();
        if status.is_success() {
            return Ok(status.as_u16());
        }
        if status == reqwest::StatusCode::NOT_FOUND || status == reqwest::StatusCode::GONE {
            return Err(PushError::Expired(status.as_u16()));
        }
        Err(PushError::Rejected(status.as_u16()))
    }

    fn vapid_token(&self, endpoint: &str) -> Result<String, PushError> {
        let url = reqwest::Url::parse(endpoint)
            .map_err(|_| PushError::Subscription("the endpoint is not a valid URL".to_owned()))?;
        if url.scheme() != "https" && url.scheme() != "http" {
            return Err(PushError::Subscription(
                "the endpoint must use http or https".to_owned(),
            ));
        }
        let audience = url.origin().ascii_serialization();
        let expires = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0)
            + VAPID_LIFETIME_SECONDS;
        let header = URL_SAFE_NO_PAD.encode(br#"{"typ":"JWT","alg":"ES256"}"#);
        let claims = URL_SAFE_NO_PAD.encode(
            json!({
                "aud": audience,
                "exp": expires,
                "sub": self.settings.subject,
            })
            .to_string()
            .as_bytes(),
        );
        let signing_input = format!("{header}.{claims}");
        let signature = self
            .key_pair
            .sign(&self.random, signing_input.as_bytes())
            .map_err(|error| PushError::Crypto(error.to_string()))?;
        Ok(format!(
            "{signing_input}.{}",
            URL_SAFE_NO_PAD.encode(signature.as_ref())
        ))
    }
}

fn conversation_topic(conversation: ConversationId) -> String {
    topic_from_raw(&conversation.to_string())
}

fn topic_from_raw(raw: &str) -> String {
    let topic: String = raw
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .take(MAX_TOPIC_LENGTH)
        .collect();
    if topic.is_empty() {
        "0".to_owned()
    } else {
        topic
    }
}

fn push_host(endpoint: &str) -> String {
    reqwest::Url::parse(endpoint)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_else(|| "invalid".to_owned())
}

fn status_reason(status: u16) -> &'static str {
    match status {
        400 => "bad_request",
        401 => "unauthorized",
        403 => "forbidden",
        404 | 410 => "expired",
        413 => "payload_too_large",
        429 => "rate_limited",
        500..=599 => "push_service_error",
        _ => "rejected",
    }
}

fn status_code(error: &PushError) -> Option<u16> {
    match error {
        PushError::Rejected(status) => Some(*status),
        PushError::Expired(status) => Some(*status),
        _ => None,
    }
}

fn failure_reason(error: &PushError) -> &'static str {
    match error {
        PushError::Rejected(status) => status_reason(*status),
        PushError::Transport(reason) if reason == "timeout" => "timeout",
        PushError::Transport(reason) if reason == "connect_failed" => "connect_failed",
        PushError::Transport(_) => "transport_error",
        PushError::Subscription(_) => "invalid_subscription",
        PushError::Crypto(_) => "crypto_failed",
        PushError::Config(_) => "configuration",
        PushError::Store(_) => "store",
        PushError::Expired(_) => "expired",
        PushError::Disabled => "disabled",
    }
}

fn test_failure(error: &PushError) -> (Option<u16>, &'static str) {
    match error {
        PushError::Rejected(status) if matches!(status, 400 | 401 | 403 | 413) => {
            (Some(*status), "rejected")
        }
        PushError::Rejected(status) if (400..=499).contains(status) => (Some(*status), "rejected"),
        PushError::Rejected(status) => (Some(*status), "unreachable"),
        PushError::Expired(status) => (Some(*status), "expired"),
        PushError::Transport(_) => (None, "unreachable"),
        PushError::Subscription(_) => (None, "unreachable"),
        PushError::Crypto(_) => (None, "unreachable"),
        PushError::Config(_) => (None, "unreachable"),
        PushError::Store(_) => (None, "unreachable"),
        PushError::Disabled => (None, "unreachable"),
    }
}

fn log_test_failure(host: &str, status: Option<u16>, reason: &str, error: &PushError) {
    match status {
        Some(status) => tracing::warn!(
            target: "poph_server::push",
            status = u64::from(status),
            host = %host,
            reason = %reason,
            error = %error,
            "Web Push test delivery failed"
        ),
        None => tracing::warn!(
            target: "poph_server::push",
            host = %host,
            reason = %reason,
            error = %error,
            "Web Push test delivery failed"
        ),
    }
}

fn transport_error(error: reqwest::Error) -> PushError {
    if error.is_timeout() {
        PushError::Transport("timeout".to_owned())
    } else if error.is_connect() {
        PushError::Transport("connect_failed".to_owned())
    } else {
        PushError::Transport("transport_error".to_owned())
    }
}

fn log_delivery_failure(event_seq: u64, target: &PushTarget, error: &PushError) {
    let host = push_host(&target.subscription.endpoint);
    let reason = failure_reason(error);
    match status_code(error) {
        Some(status) => tracing::warn!(
            target: "poph_server::push",
            event = event_seq,
            status = u64::from(status),
            host = %host,
            reason = %reason,
            "Web Push delivery failed"
        ),
        None => tracing::warn!(
            target: "poph_server::push",
            event = event_seq,
            host = %host,
            reason = %reason,
            "Web Push delivery failed"
        ),
    }
}

fn log_event_store_failure(event_seq: u64, error: &StoreError) {
    tracing::warn!(
        target: "poph_server::push",
        event = event_seq,
        reason = %"store",
        error = %error,
        "Web Push event skipped after a store error"
    );
}

fn log_target_store_failure(
    event_seq: u64,
    step: &'static str,
    target: &PushTarget,
    error: &StoreError,
) {
    let host = push_host(&target.subscription.endpoint);
    tracing::warn!(
        target: "poph_server::push",
        event = event_seq,
        step = %step,
        host = %host,
        reason = %"store",
        error = %error,
        "Web Push target operation failed"
    );
}

fn decode(value: &str, label: &str) -> Result<Vec<u8>, PushError> {
    URL_SAFE_NO_PAD
        .decode(value)
        .map_err(|error| PushError::Config(format!("the VAPID {label} is not base64url: {error}")))
}

fn encrypt(p256dh: &str, auth: &str, payload: &[u8]) -> Result<Vec<u8>, PushError> {
    let peer = decode_subscription(p256dh, "p256dh")?;
    let auth = decode_subscription(auth, "auth")?;
    if peer.len() != 65 || peer[0] != 0x04 {
        return Err(PushError::Subscription(
            "p256dh must be an uncompressed P-256 point".to_owned(),
        ));
    }
    if auth.is_empty() {
        return Err(PushError::Subscription("auth is empty".to_owned()));
    }
    let random = SystemRandom::new();
    let ephemeral =
        agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &random).map_err(crypto)?;
    let public = ephemeral.compute_public_key().map_err(crypto)?;
    let shared = agreement::agree_ephemeral(
        ephemeral,
        &agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, &peer),
        |material| material.to_vec(),
    )
    .map_err(|_| PushError::Crypto("the p256dh key was refused".to_owned()))?;
    let ikm = derive(
        &auth,
        &shared,
        &[&b"WebPush: info\0"[..], &peer[..], public.as_ref()],
        32,
    )?;
    let mut salt = [0u8; 16];
    random.fill(&mut salt).map_err(crypto)?;
    let cek = derive(&salt, &ikm, &[b"Content-Encoding: aes128gcm\0"], 16)?;
    let nonce = derive(&salt, &ikm, &[b"Content-Encoding: nonce\0"], 12)?;
    let mut record = payload.to_vec();
    record.push(0x02);
    let key =
        aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &cek).map_err(crypto)?);
    let mut nonce_bytes = [0u8; 12];
    nonce_bytes.copy_from_slice(&nonce);
    key.seal_in_place_append_tag(
        aead::Nonce::assume_unique_for_key(nonce_bytes),
        aead::Aad::empty(),
        &mut record,
    )
    .map_err(crypto)?;
    let mut body = Vec::with_capacity(16 + 4 + 1 + 65 + record.len());
    body.extend_from_slice(&salt);
    body.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    body.push(u8::try_from(public.as_ref().len()).unwrap_or(65));
    body.extend_from_slice(public.as_ref());
    body.extend_from_slice(&record);
    Ok(body)
}

fn decode_subscription(value: &str, label: &str) -> Result<Vec<u8>, PushError> {
    URL_SAFE_NO_PAD
        .decode(value)
        .map_err(|error| PushError::Subscription(format!("{label} is not base64url: {error}")))
}

struct KeyLength(usize);

impl hkdf::KeyType for KeyLength {
    fn len(&self) -> usize {
        self.0
    }
}

fn derive(salt: &[u8], secret: &[u8], info: &[&[u8]], length: usize) -> Result<Vec<u8>, PushError> {
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(secret);
    let okm = prk.expand(info, KeyLength(length)).map_err(crypto)?;
    let mut output = vec![0u8; length];
    okm.fill(&mut output).map_err(crypto)?;
    Ok(output)
}

fn crypto(_: ring::error::Unspecified) -> PushError {
    PushError::Crypto("ring refused the operation".to_owned())
}

pub fn start(state: &ServerState) -> Option<JoinHandle<()>> {
    let service = state.push.clone()?;
    let store = state.store.clone();
    Some(tokio::spawn(async move {
        let mut cursor = match store.push_subscriptions().latest_event_seq() {
            Ok(cursor) => cursor,
            Err(error) => {
                tracing::error!(target: "poph_server::push", %error, "Web Push worker could not read the event cursor");
                return;
            }
        };
        let mut interval = tokio::time::interval(INTERVAL);
        loop {
            interval.tick().await;
            match service.process_pending(&store, cursor, LIMIT_EVENTS).await {
                Ok(report) => cursor = report.cursor,
                Err(error) => {
                    tracing::warn!(target: "poph_server::push", %error, "Web Push worker failed to read events")
                }
            }
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn topic_is_the_conversation_hex_without_dashes() {
        let raw = "0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b";
        let topic = topic_from_raw(raw);
        assert_eq!(topic, "0190a1b2c3d47e5f8a9b0c1d2e3f4a5b");
        assert_eq!(topic.len(), 32);
        assert!(
            topic
                .chars()
                .all(|character| character.is_ascii_alphanumeric()
                    || character == '-'
                    || character == '_')
        );
    }

    #[test]
    fn topic_clamps_long_and_unsafe_values() {
        let raw = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-tail".repeat(3);
        let topic = topic_from_raw(&raw);
        assert!(topic.len() <= MAX_TOPIC_LENGTH);
        assert_eq!(topic.len(), 32);
        assert!(
            topic
                .chars()
                .all(|character| character.is_ascii_alphanumeric())
        );
        assert_eq!(topic_from_raw("---"), "0");
    }

    #[test]
    fn statuses_map_to_distinct_reasons() {
        let codes = [400u16, 401, 403, 413, 429, 500];
        let reasons: Vec<&str> = codes.iter().map(|code| status_reason(*code)).collect();
        for (index, reason) in reasons.iter().enumerate() {
            assert!(!reason.is_empty());
            for other in &reasons[index + 1..] {
                assert_ne!(reason, other, "reasons collide for {codes:?}");
            }
        }
        assert_eq!(status_reason(404), "expired");
        assert_eq!(status_reason(410), "expired");
    }

    #[test]
    fn host_strips_the_endpoint_path_and_query() {
        assert_eq!(
            push_host("https://fcm.googleapis.com/wp/secret-path?key=secret"),
            "fcm.googleapis.com"
        );
        assert_eq!(push_host("not a url"), "invalid");
    }
}
