use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use poph_store::{OrgEvent, PushTarget, Store, StoreError};
use poph_types::{ConversationId, OrgId, Sensitive};
use ring::aead;
use ring::agreement;
use ring::hkdf;
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{self, EcdsaKeyPair};
use serde_json::{Value, json};
use tokio::task::JoinHandle;

use crate::ServerState;

pub const ENV_PRIVATE_KEY: &str = "POPH_VAPID_PRIVATE_KEY";
pub const ENV_PUBLIC_KEY: &str = "POPH_VAPID_PUBLIC_KEY";
pub const ENV_SUBJECT: &str = "POPH_VAPID_SUBJECT";

pub const DEFAULT_TTL_SECONDS: u32 = 3600;
const INTERVAL: Duration = Duration::from_secs(1);
const LIMIT_EVENTS: u32 = poph_store::LIMIT_PUSH_EVENTS;
const RECORD_SIZE: u32 = 4096;
const VAPID_LIFETIME_SECONDS: u64 = 12 * 60 * 60;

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
    Expired,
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DispatchReport {
    pub cursor: u64,
    pub delivered: usize,
    pub failed: usize,
}

impl std::fmt::Debug for PushService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PushService")
            .field("settings", &self.settings)
            .finish()
    }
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
        for event in events {
            report.cursor = report.cursor.max(event.seq);
            let Some(conversation) = event.conversation_id else {
                continue;
            };
            let payload = serde_json::from_str::<Value>(&event.payload).unwrap_or(Value::Null);
            let targets = store
                .push_subscriptions()
                .targets(event.org_id, conversation)?;
            for target in targets {
                let Some(kind) = wanted(&event, &payload, &target) else {
                    continue;
                };
                let notification = notification(event.org_id, conversation, &target, kind);
                match self.deliver(&target, &notification).await {
                    Ok(()) => report.delivered += 1,
                    Err(PushError::Expired) => {
                        store
                            .push_subscriptions()
                            .remove_endpoint(event.org_id, &target.subscription.endpoint)?;
                        report.failed += 1;
                    }
                    Err(error) => {
                        report.failed += 1;
                        tracing::warn!(
                            target: "poph_server::push",
                            event = event.seq,
                            subscription = %target.subscription.id,
                            %error,
                            "Web Push delivery failed"
                        );
                    }
                }
            }
        }
        Ok(report)
    }

    async fn deliver(&self, target: &PushTarget, notification: &Value) -> Result<(), PushError> {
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
            .header(
                "Authorization",
                format!("vapid t={token}, k={}", self.public_key),
            )
            .body(body)
            .send()
            .await
            .map_err(|error| PushError::Transport(error.to_string()))?;
        let status = response.status();
        if status.is_success() {
            return Ok(());
        }
        if status == reqwest::StatusCode::NOT_FOUND || status == reqwest::StatusCode::GONE {
            return Err(PushError::Expired);
        }
        Err(PushError::Rejected(status.as_u16()))
    }

    fn vapid_token(&self, endpoint: &str) -> Result<String, PushError> {
        let url = reqwest::Url::parse(endpoint)
            .map_err(|error| PushError::Subscription(error.to_string()))?;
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum PushKind {
    Message,
    Assignment,
}

impl PushKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Message => "message.created",
            Self::Assignment => "assignment.changed",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Message => "New message",
            Self::Assignment => "New assignment",
        }
    }
}

fn wanted(event: &OrgEvent, payload: &Value, target: &PushTarget) -> Option<PushKind> {
    match event.kind.as_str() {
        poph_store::EVENT_MESSAGE_CREATED => {
            let direction = payload.get("direction").and_then(Value::as_str);
            if target.channel != "internal" && direction != Some("in") {
                return None;
            }
            let author = payload.get("author_id").and_then(Value::as_str);
            if author == Some(target.subscription.actor_id.as_str()) {
                return None;
            }
            Some(PushKind::Message)
        }
        poph_store::EVENT_ASSIGNMENT_CHANGED => {
            let actor = payload.get("actor_id").and_then(Value::as_str);
            if actor == Some(target.subscription.actor_id.as_str()) {
                return None;
            }
            match payload.get("assignee_id").and_then(Value::as_str) {
                Some(assignee) if assignee != target.subscription.actor_id => None,
                _ => Some(PushKind::Assignment),
            }
        }
        _ => None,
    }
}

fn notification(
    org: OrgId,
    conversation: ConversationId,
    target: &PushTarget,
    kind: PushKind,
) -> Value {
    let department = target.department.clone();
    let body = match department.as_deref() {
        Some(name) => format!("{name} · {}", channel_label(&target.channel)),
        None => channel_label(&target.channel),
    };
    json!({
        "version": 1,
        "kind": kind.as_str(),
        "title": kind.title(),
        "body": body,
        "org_id": org.to_string(),
        "conversation_id": conversation.to_string(),
        "department": department,
        "channel": target.channel,
        "url": format!("/orgs/{org}/inbox/{conversation}"),
    })
}

fn channel_label(channel: &str) -> String {
    match channel {
        "whatsapp" => "WhatsApp".to_owned(),
        "internal" => "Internal chat".to_owned(),
        "site" => "Site chat".to_owned(),
        "email" => "Email".to_owned(),
        other => {
            let mut characters = other.chars();
            match characters.next() {
                Some(first) => first.to_uppercase().collect::<String>() + characters.as_str(),
                None => "Channel".to_owned(),
            }
        }
    }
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
    fn channel_labels_are_human_readable() {
        assert_eq!(channel_label("whatsapp"), "WhatsApp");
        assert_eq!(channel_label("internal"), "Internal chat");
        assert_eq!(channel_label("telegram"), "Telegram");
        assert_eq!(channel_label(""), "Channel");
    }

    #[test]
    fn notification_body_omits_the_department_when_absent() {
        let target = |department: Option<&str>| PushTarget {
            subscription: poph_store::PushSubscription {
                id: poph_types::PushSubscriptionId::generate(),
                org_id: OrgId::generate(),
                actor_id: "user:ana".to_owned(),
                endpoint: "https://push.example.test/1".to_owned(),
                p256dh: String::new(),
                auth: String::new(),
                created_at: 0,
            },
            channel: "whatsapp".to_owned(),
            department: department.map(str::to_owned),
            assignee_id: None,
        };
        let without = notification(
            OrgId::generate(),
            ConversationId::generate(),
            &target(None),
            PushKind::Message,
        );
        assert_eq!(without["body"], "WhatsApp");
        assert_eq!(without["department"], Value::Null);
        let with = notification(
            OrgId::generate(),
            ConversationId::generate(),
            &target(Some("Support")),
            PushKind::Message,
        );
        assert_eq!(with["body"], "Support · WhatsApp");
        assert_eq!(with["department"], "Support");
    }
}
