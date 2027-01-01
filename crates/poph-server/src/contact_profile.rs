use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use poph_evolution::{NumberStatus, ProfileData};
use poph_store::contact_names::sanitize_details;
use poph_types::{ContactObservation, IntegrationId, OrgId};
use serde_json::{Value, json};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

use crate::ServerState;

pub const PROFILE_VALIDITY_MS: i64 = 30 * 24 * 60 * 60 * 1000;
pub const PROFILE_PER_MINUTE: u32 = 6;
pub const PROFILE_PER_DAY: u32 = 200;
pub const ACTIVE_CONTACT_CHECK_PER_ACTOR_MINUTE: u32 = 10;
pub const ACTIVE_CONTACT_CHECK_PER_LINE_MINUTE: u32 = 20;
pub const ACTIVE_CONTACT_CHECK_PER_LINE_DAY: u32 = 500;
pub const ACTIVE_CONTACT_NUMBER_CACHE_MS: i64 = 10 * 60 * 1000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileTarget {
    pub integration_id: IntegrationId,
    pub external_key: String,
    pub phone: Option<String>,
    pub alias: Option<String>,
    pub line_phone: Option<String>,
    pub details_at: Option<i64>,
}

impl ProfileTarget {
    pub fn is_fresh(&self, now: i64) -> bool {
        self.details_at
            .is_some_and(|at| now.saturating_sub(at) < PROFILE_VALIDITY_MS)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshOutcome {
    Updated,
    Unavailable,
    NotApplicable,
    Failed(&'static str),
}

struct IntegrationTokens {
    minute: f64,
    minute_at: i64,
    day: f64,
    day_at: i64,
}

impl IntegrationTokens {
    fn new(now: i64, per_minute: u32, per_day: u32) -> Self {
        Self {
            minute: f64::from(per_minute),
            minute_at: now,
            day: f64::from(per_day),
            day_at: now,
        }
    }

    fn refill(&mut self, now: i64, per_minute: u32, per_day: u32) {
        if now > self.minute_at {
            let elapsed = (now - self.minute_at) as f64;
            self.minute = (self.minute + elapsed * f64::from(per_minute) / 60_000.0)
                .min(f64::from(per_minute));
            self.minute_at = now;
        }
        if now > self.day_at {
            let elapsed = (now - self.day_at) as f64;
            self.day =
                (self.day + elapsed * f64::from(per_day) / 86_400_000.0).min(f64::from(per_day));
            self.day_at = now;
        }
    }
}

struct ActorTokens {
    minute: f64,
    minute_at: i64,
}

impl ActorTokens {
    fn new(now: i64, per_minute: u32) -> Self {
        Self {
            minute: f64::from(per_minute),
            minute_at: now,
        }
    }

    fn refill(&mut self, now: i64, per_minute: u32) {
        if now > self.minute_at {
            let elapsed = (now - self.minute_at) as f64;
            self.minute = (self.minute + elapsed * f64::from(per_minute) / 60_000.0)
                .min(f64::from(per_minute));
            self.minute_at = now;
        }
    }
}

#[derive(Debug, Clone)]
struct CachedNumberStatus {
    status: NumberStatus,
    stored_at: i64,
}

type ProfileLockKey = (OrgId, IntegrationId, String);
type RateLimitKey = (OrgId, IntegrationId);
type ActorRateLimitKey = (OrgId, String);
type NumberCacheKey = (OrgId, IntegrationId, String);

pub struct ContactProfile {
    locks: Mutex<HashMap<ProfileLockKey, Weak<AsyncMutex<()>>>>,
    rate_limits: Mutex<HashMap<RateLimitKey, IntegrationTokens>>,
    actor_rates: Mutex<HashMap<ActorRateLimitKey, ActorTokens>>,
    check_rates: Mutex<HashMap<RateLimitKey, IntegrationTokens>>,
    number_cache: Mutex<HashMap<NumberCacheKey, CachedNumberStatus>>,
}

impl Default for ContactProfile {
    fn default() -> Self {
        Self::new()
    }
}

impl ContactProfile {
    pub fn new() -> Self {
        Self {
            locks: Mutex::new(HashMap::new()),
            rate_limits: Mutex::new(HashMap::new()),
            actor_rates: Mutex::new(HashMap::new()),
            check_rates: Mutex::new(HashMap::new()),
            number_cache: Mutex::new(HashMap::new()),
        }
    }

    pub async fn acquire(
        &self,
        org: OrgId,
        integration: IntegrationId,
        key: &str,
    ) -> OwnedMutexGuard<()> {
        let lock = {
            let mut locks = self
                .locks
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            locks.retain(|_, held| held.upgrade().is_some());
            let map_key = (org, integration, key.to_owned());
            match locks.get(&map_key).and_then(Weak::upgrade) {
                Some(held) => held,
                None => {
                    let created = Arc::new(AsyncMutex::new(()));
                    locks.insert(map_key, Arc::downgrade(&created));
                    created
                }
            }
        };
        lock.lock_owned().await
    }

    pub fn take_rate(&self, org: OrgId, integration: IntegrationId, now: i64) -> bool {
        self.take_rate_with(org, integration, now, PROFILE_PER_MINUTE, PROFILE_PER_DAY)
    }

    fn take_rate_with(
        &self,
        org: OrgId,
        integration: IntegrationId,
        now: i64,
        per_minute: u32,
        per_day: u32,
    ) -> bool {
        let mut limits = self
            .rate_limits
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let tokens = limits
            .entry((org, integration))
            .or_insert_with(|| IntegrationTokens::new(now, per_minute, per_day));
        tokens.refill(now, per_minute, per_day);
        if tokens.minute >= 1.0 && tokens.day >= 1.0 {
            tokens.minute -= 1.0;
            tokens.day -= 1.0;
            true
        } else {
            false
        }
    }

    pub fn take_active_contact_check(
        &self,
        org: OrgId,
        actor: &str,
        integration: IntegrationId,
        now: i64,
    ) -> bool {
        self.take_active_contact_check_with(
            org,
            actor,
            integration,
            now,
            ACTIVE_CONTACT_CHECK_PER_ACTOR_MINUTE,
            ACTIVE_CONTACT_CHECK_PER_LINE_MINUTE,
            ACTIVE_CONTACT_CHECK_PER_LINE_DAY,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn take_active_contact_check_with(
        &self,
        org: OrgId,
        actor: &str,
        integration: IntegrationId,
        now: i64,
        per_actor_minute: u32,
        per_line_minute: u32,
        per_line_day: u32,
    ) -> bool {
        let mut actors = self
            .actor_rates
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let actor_tokens = actors
            .entry((org, actor.to_owned()))
            .or_insert_with(|| ActorTokens::new(now, per_actor_minute));
        actor_tokens.refill(now, per_actor_minute);
        let mut lines = self
            .check_rates
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let line_tokens = lines
            .entry((org, integration))
            .or_insert_with(|| IntegrationTokens::new(now, per_line_minute, per_line_day));
        line_tokens.refill(now, per_line_minute, per_line_day);
        if actor_tokens.minute >= 1.0 && line_tokens.minute >= 1.0 && line_tokens.day >= 1.0 {
            actor_tokens.minute -= 1.0;
            line_tokens.minute -= 1.0;
            line_tokens.day -= 1.0;
            true
        } else {
            false
        }
    }

    pub fn cached_number(
        &self,
        org: OrgId,
        integration: IntegrationId,
        digits: &str,
        now: i64,
    ) -> Option<NumberStatus> {
        let mut cache = self
            .number_cache
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let key = (org, integration, digits.to_owned());
        let expired = cache.get(&key).is_some_and(|entry| {
            now.saturating_sub(entry.stored_at) >= ACTIVE_CONTACT_NUMBER_CACHE_MS
        });
        if expired {
            cache.remove(&key);
            return None;
        }
        cache.get(&key).map(|entry| entry.status.clone())
    }

    pub fn store_number(
        &self,
        org: OrgId,
        integration: IntegrationId,
        digits: &str,
        status: NumberStatus,
        now: i64,
    ) {
        let mut cache = self
            .number_cache
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        cache.retain(|_, entry| {
            now.saturating_sub(entry.stored_at) < ACTIVE_CONTACT_NUMBER_CACHE_MS
        });
        cache.insert(
            (org, integration, digits.to_owned()),
            CachedNumberStatus {
                status,
                stored_at: now,
            },
        );
    }
}

pub fn schedule_contact_profile(
    state: &ServerState,
    org: OrgId,
    integration: IntegrationId,
    external_key: String,
    phone: Option<String>,
    alias: Option<String>,
) {
    let external_key = external_key.trim().to_owned();
    if external_key.is_empty() {
        return;
    }
    let phone = phone
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let alias = alias
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty() && *value != external_key)
        .map(str::to_owned);
    let key = phone.clone().unwrap_or_else(|| external_key.clone());
    let _ = state.avatar_sync.request(
        org,
        integration,
        crate::avatar_sync::AvatarKind::Contact,
        key,
    );
    let now = state.store.now();
    let details_at = state
        .store
        .contacts()
        .profile_details_at(org, integration, &external_key, phone.as_deref())
        .unwrap_or(None);
    let target = ProfileTarget {
        integration_id: integration,
        external_key,
        phone,
        alias,
        line_phone: crate::contact_events::channel_phone(state, org, integration),
        details_at,
    };
    if target.is_fresh(now) {
        return;
    }
    if !state.contact_profile.take_rate(org, integration, now) {
        return;
    }
    let state = state.clone();
    tokio::spawn(async move {
        let _guard = state
            .contact_profile
            .acquire(org, integration, &target.external_key)
            .await;
        let _ = refresh_contact_profile(&state, org, &target).await;
    });
}

pub async fn refresh_contact_profile(
    state: &ServerState,
    org: OrgId,
    target: &ProfileTarget,
) -> RefreshOutcome {
    let Some(client) = state
        .whatsapp_resolver()
        .by_integration(org, target.integration_id)
        .and_then(|channel| channel.client)
    else {
        return RefreshOutcome::Unavailable;
    };
    let number = target
        .phone
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(target.external_key.as_str());
    let profile = match client.fetch_contact_profile(number).await {
        Ok(profile) => profile,
        Err(error) => {
            let code = crate::avatar_sync::evolution_failure_code(&error);
            tracing::info!(
                target: "poph_server::contact_profile",
                org = %org,
                integration = %target.integration_id,
                outcome = code,
                "contact profile refresh failed"
            );
            return RefreshOutcome::Failed(code);
        }
    };
    let Some(observation) = observation_from_profile(target, &profile, state.store.now()) else {
        return RefreshOutcome::NotApplicable;
    };
    let observation = crate::contact_events::to_store(observation);
    match state
        .store
        .contacts()
        .apply_observations(org, target.integration_id, &[observation])
    {
        Ok(_) => RefreshOutcome::Updated,
        Err(_) => RefreshOutcome::Failed("failed_store"),
    }
}

fn observation_from_profile(
    target: &ProfileTarget,
    profile: &ProfileData,
    observed_at: i64,
) -> Option<ContactObservation> {
    let sanitized = sanitize_profile(profile);
    let number = target
        .phone
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(target.external_key.as_str());
    let alias = target
        .alias
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty() && *value != number);
    let mut observation = poph_evolution::profile_observation(
        number,
        alias,
        &sanitized,
        target.line_phone.as_deref(),
        observed_at,
    )?;
    let details = observation
        .details
        .as_ref()
        .and_then(sanitize_details)
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .unwrap_or_else(|| json!({"version": 1}));
    observation.details = Some(details);
    Some(observation)
}

fn sanitize_profile(profile: &ProfileData) -> ProfileData {
    let status = sanitize_value(&profile.status);
    let business = filter_websites(&sanitize_value(&profile.business));
    ProfileData { status, business }
}

fn sanitize_value(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(plain_text(text)),
        Value::Array(items) => Value::Array(items.iter().map(sanitize_value).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, item)| (key.clone(), sanitize_value(item)))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn plain_text(raw: &str) -> String {
    if !looks_like_html(raw) {
        return raw.to_owned();
    }
    match poph_files::readers::text::extract_html(raw.as_bytes(), raw.chars().count().max(1)) {
        Ok(loaded) => loaded.text.split_whitespace().collect::<Vec<_>>().join(" "),
        Err(_) => raw.to_owned(),
    }
}

fn looks_like_html(raw: &str) -> bool {
    let mut characters = raw.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '<'
            && let Some(next) = characters.peek()
            && (next.is_ascii_alphabetic() || matches!(*next, '/' | '!' | '?'))
        {
            return true;
        }
    }
    false
}

fn filter_websites(business: &Value) -> Value {
    let mut copy = business.clone();
    let Some(object) = copy.as_object_mut() else {
        return copy;
    };
    for key in ["websites", "website"] {
        let Some(value) = object.get(key).cloned() else {
            continue;
        };
        let single = matches!(value, Value::String(_));
        let filtered: Vec<Value> = match value {
            Value::String(text) if is_http_url(&text) => vec![Value::String(text)],
            Value::String(_) => Vec::new(),
            Value::Array(items) => items
                .into_iter()
                .filter(|item| item.as_str().is_some_and(is_http_url))
                .collect(),
            _ => Vec::new(),
        };
        if filtered.is_empty() {
            object.remove(key);
        } else if single {
            if let Some(first) = filtered.into_iter().next() {
                object.insert(key.to_owned(), first);
            }
        } else {
            object.insert(key.to_owned(), Value::Array(filtered));
        }
    }
    copy
}

fn is_http_url(text: &str) -> bool {
    let trimmed = text.trim();
    let lower = trimmed.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"));
    rest.is_some_and(|value| !value.is_empty() && !trimmed.chars().any(char::is_whitespace))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limit_enforces_minute_and_day_windows_per_channel() {
        let profile = ContactProfile::new();
        let org = OrgId::generate();
        let channel = IntegrationId::generate();
        let other_channel = IntegrationId::generate();
        let now = 1_800_000_000_000;
        assert!(profile.take_rate_with(org, channel, now, 2, 10));
        assert!(profile.take_rate_with(org, channel, now, 2, 10));
        assert!(!profile.take_rate_with(org, channel, now, 2, 10));
        assert!(profile.take_rate_with(org, other_channel, now, 2, 10));
        assert!(profile.take_rate_with(org, channel, now + 60_000, 2, 10));

        let daily = ContactProfile::new();
        assert!(daily.take_rate_with(org, channel, now, 10, 2));
        assert!(daily.take_rate_with(org, channel, now, 10, 2));
        assert!(!daily.take_rate_with(org, channel, now, 10, 2));
        assert!(daily.take_rate_with(org, channel, now + 86_400_000, 10, 2));
    }

    #[test]
    fn active_contact_check_limits_are_separate_from_profile_limits() {
        let profile = ContactProfile::new();
        let org = OrgId::generate();
        let channel = IntegrationId::generate();
        let now = 1_800_000_000_000;
        for _ in 0..PROFILE_PER_MINUTE {
            assert!(profile.take_rate(org, channel, now));
        }
        assert!(!profile.take_rate(org, channel, now));
        for index in 0..ACTIVE_CONTACT_CHECK_PER_ACTOR_MINUTE {
            assert!(profile.take_active_contact_check(
                org,
                "user:ana",
                channel,
                now + i64::from(index)
            ));
        }
        assert!(!profile.take_active_contact_check(org, "user:ana", channel, now + 20));
        assert!(profile.take_active_contact_check(org, "user:bruno", channel, now + 20));
        let profile_channel = ContactProfile::new();
        for _ in 0..PROFILE_PER_MINUTE {
            assert!(profile_channel.take_rate(org, channel, now));
        }
        for index in 0..ACTIVE_CONTACT_CHECK_PER_ACTOR_MINUTE {
            assert!(profile_channel.take_active_contact_check(
                org,
                "user:ana",
                channel,
                now + i64::from(index)
            ));
        }
    }

    #[test]
    fn active_contact_line_limit_enforces_minute_and_day_windows() {
        let profile = ContactProfile::new();
        let org = OrgId::generate();
        let channel = IntegrationId::generate();
        let now = 1_800_000_000_000;
        for index in 0..ACTIVE_CONTACT_CHECK_PER_LINE_MINUTE {
            let actor = format!("user:person{index}");
            assert!(profile.take_active_contact_check(org, &actor, channel, now));
        }
        assert!(!profile.take_active_contact_check(org, "user:bruno", channel, now));
        assert!(profile.take_active_contact_check(org, "user:ana", channel, now + 60_000));

        let daily = ContactProfile::new();
        for _ in 0..ACTIVE_CONTACT_CHECK_PER_LINE_DAY {
            assert!(daily.take_active_contact_check_with(
                org,
                "user:ana",
                channel,
                now,
                10_000,
                10_000,
                ACTIVE_CONTACT_CHECK_PER_LINE_DAY,
            ));
        }
        assert!(!daily.take_active_contact_check_with(
            org,
            "user:ana",
            channel,
            now,
            10_000,
            10_000,
            ACTIVE_CONTACT_CHECK_PER_LINE_DAY,
        ));
        let small_day = ContactProfile::new();
        assert!(small_day.take_active_contact_check_with(org, "user:ana", channel, now, 10, 10, 2));
        assert!(small_day.take_active_contact_check_with(org, "user:ana", channel, now, 10, 10, 2));
        assert!(
            !small_day.take_active_contact_check_with(org, "user:ana", channel, now, 10, 10, 2)
        );
    }

    #[test]
    fn number_cache_keeps_valid_results_for_ten_minutes() {
        let profile = ContactProfile::new();
        let org = OrgId::generate();
        let channel = IntegrationId::generate();
        let now = 1_800_000_000_000;
        let status = NumberStatus {
            exists: true,
            phone: Some("5511990000001".to_owned()),
            jid: Some("5511990000001@s.whatsapp.net".to_owned()),
            lid: None,
        };
        profile.store_number(org, channel, "5511990000001", status.clone(), now);
        assert_eq!(
            profile.cached_number(org, channel, "5511990000001", now + 599_999),
            Some(status)
        );
        assert_eq!(
            profile.cached_number(org, channel, "5511990000001", now + 600_000),
            None
        );
        let other_channel = IntegrationId::generate();
        assert_eq!(
            profile.cached_number(org, other_channel, "5511990000001", now),
            None
        );
    }

    #[test]
    fn profile_text_strips_html_and_keeps_only_http_links() {
        let profile = ProfileData {
            status: json!({"status": "<b>Hello</b> <script>alert(1)</script> world"}),
            business: json!({
                "description": "<p>A fictional shop</p>",
                "website": "javascript:alert(1)",
                "websites": [
                    "https://example.test",
                    "http://plain.example.test",
                    "ftp://files.example.test",
                    "<i>javascript:alert(1)</i>"
                ],
                "profilePicUrl": "https://cdn.example.test/temporary"
            }),
        };
        let observation = observation_from_profile(
            &ProfileTarget {
                integration_id: IntegrationId::generate(),
                external_key: "5511000000000".to_owned(),
                phone: Some("5511000000000".to_owned()),
                alias: None,
                line_phone: None,
                details_at: None,
            },
            &profile,
            1_800_000_000_000,
        )
        .expect("observation");
        let details = observation.details.expect("details");
        assert_eq!(details["about"], json!("Hello world"));
        assert_eq!(
            details["business"]["description"],
            json!("A fictional shop")
        );
        assert_eq!(
            details["business"]["website"],
            json!(["https://example.test", "http://plain.example.test"])
        );
        let serialized = details.to_string();
        assert!(!serialized.contains("temporary"));
        assert!(!serialized.contains("profilePicUrl"));
        assert!(!serialized.contains("<"));
    }
}
