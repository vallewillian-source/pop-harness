use std::collections::{BTreeMap, BTreeSet};

use poph_types::config::AvatarsConfig;
use poph_types::{ConversationId, DomainError, IntegrationId, OrgId};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::model::Conversation;
use crate::repos::column_id;
use crate::repos::org_events::{EVENT_CONVERSATION_AVATAR, write as write_org_event};

pub const AVATAR_LEASE_MS: i64 = 60_000;
pub const AVATAR_CLOCK_SKEW_MS: i64 = 5 * 60_000;
pub const AVATAR_SWEEP_EXPIRED_MS: i64 = 7 * 24 * 60 * 60 * 1000;
pub const AVATAR_EVENT_WINDOW_MS: i64 = 30 * 24 * 60 * 60 * 1000;
pub const AVATAR_EVENT_LIMIT: usize = 5;
pub const AVATAR_ORPHAN_GRACE_MS: i64 = 60 * 60 * 1000;
pub const AVATAR_FAILURE_BACKOFF_MS: [i64; 4] = [
    15 * 60 * 1000,
    60 * 60 * 1000,
    6 * 60 * 60 * 1000,
    24 * 60 * 60 * 1000,
];

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
const HARD_MAX_AGE_MS: i64 = 20 * DAY_MS;
const AVATAR_VANISHED_INTEGRATION: &str = "NOT EXISTS (SELECT 1 FROM integrations i WHERE i.id = contact_avatars.integration_id AND i.org_id = contact_avatars.org_id)";
const AVATAR_WITHOUT_CONVERSATION: &str = "(kind = 'contact' AND NOT EXISTS (SELECT 1 FROM conversations c WHERE c.org_id = contact_avatars.org_id AND c.integration_id = contact_avatars.integration_id AND c.channel = 'whatsapp' AND c.external_peer = contact_avatars.identity_key) AND NOT EXISTS (SELECT 1 FROM channel_contacts cc WHERE cc.org_id = contact_avatars.org_id AND cc.integration_id = contact_avatars.integration_id AND (cc.external_key = contact_avatars.identity_key OR cc.phone = contact_avatars.identity_key OR cc.alias = contact_avatars.identity_key))) OR (kind = 'account' AND NOT EXISTS (SELECT 1 FROM conversations c WHERE c.org_id = contact_avatars.org_id AND c.integration_id = contact_avatars.integration_id AND c.channel = 'whatsapp'))";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvatarKind {
    Contact,
    Account,
}

impl AvatarKind {
    pub fn as_text(self) -> &'static str {
        match self {
            AvatarKind::Contact => "contact",
            AvatarKind::Account => "account",
        }
    }

    pub fn from_text(value: &str) -> TransitionOutcome<Self> {
        match value {
            "contact" => Ok(AvatarKind::Contact),
            "account" => Ok(AvatarKind::Account),
            other => Err(StoreError::Internal(format!(
                "unknown avatar kind in the database: `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvatarSource {
    Stored,
    Live,
}

impl AvatarSource {
    pub fn as_text(self) -> &'static str {
        match self {
            AvatarSource::Stored => "stored",
            AvatarSource::Live => "live",
        }
    }

    pub fn from_text(value: &str) -> TransitionOutcome<Self> {
        match value {
            "stored" => Ok(AvatarSource::Stored),
            "live" => Ok(AvatarSource::Live),
            other => Err(StoreError::Internal(format!(
                "unknown avatar source in the database: `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvatarChange {
    Changed,
    Same,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarKey {
    pub integration_id: IntegrationId,
    pub kind: AvatarKind,
    pub identity_key: String,
}

impl AvatarKey {
    pub fn contact(integration_id: IntegrationId, identity_key: impl Into<String>) -> Self {
        Self {
            integration_id,
            kind: AvatarKind::Contact,
            identity_key: identity_key.into(),
        }
    }

    pub fn account(integration_id: IntegrationId, identity_key: impl Into<String>) -> Self {
        Self {
            integration_id,
            kind: AvatarKind::Account,
            identity_key: identity_key.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarContact {
    pub external_key: String,
    pub phone: Option<String>,
    pub alias: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AvatarVersions {
    pub contact: Option<String>,
    pub account: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarEntry {
    pub version: String,
    pub sha256: String,
    pub mime: String,
    pub valid_until: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarLookup {
    pub entry: Option<AvatarEntry>,
    pub needs_refresh: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AvatarAges {
    pub max_age_days: u32,
    pub refresh_after_days: u32,
    pub absent_days: u32,
}

impl Default for AvatarAges {
    fn default() -> Self {
        Self {
            max_age_days: 20,
            refresh_after_days: 14,
            absent_days: 3,
        }
    }
}

impl AvatarAges {
    pub fn from_config(config: &AvatarsConfig) -> Self {
        Self {
            max_age_days: config.effective_max_age_days(),
            refresh_after_days: config.effective_refresh_after_days(),
            absent_days: config.effective_absent_days(),
        }
        .normalized()
    }

    fn normalized(self) -> Self {
        let max_age_days = self.max_age_days.clamp(1, 20);
        Self {
            max_age_days,
            refresh_after_days: self.refresh_after_days.min(max_age_days - 1),
            absent_days: self.absent_days.min(20),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AvatarImage<'a> {
    pub sha256: &'a str,
    pub mime: &'a str,
    pub size_bytes: u64,
    pub width: u32,
    pub height: u32,
    pub source: AvatarSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AvatarFailure {
    pub failures: u32,
    pub next_attempt_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AvatarLimits {
    pub per_org_entries: u64,
    pub per_org_bytes: u64,
    pub total_bytes: u64,
}

impl AvatarLimits {
    pub fn from_config(config: &AvatarsConfig) -> Self {
        Self {
            per_org_entries: config.per_org_entries,
            per_org_bytes: config.per_org_bytes,
            total_bytes: config.total_bytes,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AvatarUsage {
    pub entries: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarStoredHash {
    pub org_id: OrgId,
    pub sha256: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AvatarEviction {
    pub entries: u64,
    pub hashes: Vec<AvatarStoredHash>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AvatarDeletion {
    pub entries: u64,
    pub hashes: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AvatarSweepCounts {
    pub vanished_integrations: u64,
    pub without_conversation: u64,
    pub expired: u64,
}

impl AvatarSweepCounts {
    pub fn total(self) -> u64 {
        self.vanished_integrations + self.without_conversation + self.expired
    }
}

struct AvatarStateRow {
    state: String,
    version: Option<String>,
    sha256: Option<String>,
    mime: Option<String>,
    fetched_at: Option<i64>,
    valid_until: Option<i64>,
    refresh_after: Option<i64>,
    next_attempt_at: Option<i64>,
    lease_until: Option<i64>,
}

pub struct Avatars<'a>(pub(crate) &'a Store);

impl Avatars<'_> {
    pub fn contact_for_refresh(
        &self,
        org: OrgId,
        integration: IntegrationId,
        key: &str,
    ) -> TransitionOutcome<Option<AvatarContact>> {
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        let text_key = key.to_owned();
        self.0.read(move |conn| {
            conn.query_row(
                "SELECT external_key, phone, alias FROM channel_contacts
                  WHERE org_id = ?1 AND integration_id = ?2
                    AND (external_key = ?3 OR phone = ?3 OR alias = ?3)
                  ORDER BY CASE WHEN external_key = ?3 THEN 0 ELSE 1 END,
                           updated_at DESC, id
                  LIMIT 1",
                params![text_org, text_integration, text_key],
                |row| {
                    Ok(AvatarContact {
                        external_key: row.get(0)?,
                        phone: row.get(1)?,
                        alias: row.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    pub fn versions_for(
        &self,
        org: OrgId,
        conversations: &[Conversation],
    ) -> TransitionOutcome<BTreeMap<ConversationId, AvatarVersions>> {
        let now = self.0.now();
        let eligible: Vec<&Conversation> = conversations
            .iter()
            .filter(|conversation| {
                conversation.channel == "whatsapp"
                    && conversation.integration_id.is_some()
                    && conversation
                        .external_peer
                        .as_deref()
                        .is_some_and(|peer| !peer.trim().is_empty())
            })
            .collect();
        if eligible.is_empty() {
            return Ok(BTreeMap::new());
        }
        let text_org = org.to_string();
        let integrations: Vec<String> = eligible
            .iter()
            .filter_map(|conversation| conversation.integration_id.map(|id| id.to_string()))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let skew_limit = now.saturating_add(AVATAR_CLOCK_SKEW_MS);
        let hard_limit = now.saturating_sub(HARD_MAX_AGE_MS);
        let rows = self.0.read(move |conn| {
            let mut sql = String::from(
                "SELECT a.integration_id, a.kind, a.identity_key, a.version,
                        COALESCE(CASE WHEN json_valid(i.config_json)
                                      THEN json_extract(i.config_json, '$.phone')
                                 END, '')
                   FROM contact_avatars a
                   LEFT JOIN integrations i
                     ON i.org_id = a.org_id AND i.id = a.integration_id
                  WHERE a.org_id = ?1
                    AND a.state IN ('ready', 'failed')
                    AND a.version IS NOT NULL
                    AND a.version <> ''
                    AND a.sha256 IS NOT NULL
                    AND a.sha256 <> ''
                    AND a.valid_until IS NOT NULL
                    AND a.valid_until > ?2
                    AND a.fetched_at IS NOT NULL
                    AND a.fetched_at <= ?3
                    AND a.fetched_at > ?4
                    AND a.integration_id IN (",
            );
            for position in 0..integrations.len() {
                if position > 0 {
                    sql.push(',');
                }
                sql.push('?');
                sql.push_str(&(position + 5).to_string());
            }
            sql.push(')');
            let mut parameters: Vec<String> = vec![
                text_org,
                now.to_string(),
                skew_limit.to_string(),
                hard_limit.to_string(),
            ];
            parameters.extend(integrations);
            let mut statement = conn.prepare(&sql)?;
            let rows = statement.query_map(
                params_from_iter(parameters.iter().map(String::as_str)),
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                    ))
                },
            )?;
            let mut values = Vec::new();
            for row in rows {
                values.push(row?);
            }
            Ok(values)
        })?;
        let mut versions: BTreeMap<ConversationId, AvatarVersions> = BTreeMap::new();
        for (integration, kind, identity, version, phone) in rows {
            if kind == AvatarKind::Contact.as_text() {
                for conversation in &eligible {
                    if conversation
                        .integration_id
                        .is_some_and(|id| id.to_string() == integration)
                        && conversation.external_peer.as_deref() == Some(identity.as_str())
                    {
                        versions.entry(conversation.id).or_default().contact =
                            Some(version.clone());
                    }
                }
            } else if kind == AvatarKind::Account.as_text()
                && !phone.is_empty()
                && identity == phone
            {
                for conversation in &eligible {
                    if conversation
                        .integration_id
                        .is_some_and(|id| id.to_string() == integration)
                    {
                        versions.entry(conversation.id).or_default().account =
                            Some(version.clone());
                    }
                }
            }
        }
        Ok(versions)
    }

    pub fn needs_refresh(&self, org: OrgId, key: &AvatarKey, now: i64) -> TransitionOutcome<bool> {
        let (integration, kind, identity) = key_parts(key)?;
        let text_org = org.to_string();
        self.0.read(move |conn| {
            let row = read_state_row(conn, &text_org, &integration, kind, &identity)?;
            Ok(row.as_ref().is_none_or(|row| row_needs_refresh(row, now)))
        })
    }

    pub fn lookup(&self, org: OrgId, key: &AvatarKey, now: i64) -> TransitionOutcome<AvatarLookup> {
        let (integration, kind, identity) = key_parts(key)?;
        let text_org = org.to_string();
        self.0.read(move |conn| {
            let row = read_state_row(conn, &text_org, &integration, kind, &identity)?;
            Ok(match row {
                None => AvatarLookup {
                    entry: None,
                    needs_refresh: true,
                },
                Some(row) => AvatarLookup {
                    entry: row_entry(&row, now),
                    needs_refresh: row_needs_refresh(&row, now),
                },
            })
        })
    }

    pub fn keys_needing_refresh(
        &self,
        org: OrgId,
        keys: &[AvatarKey],
        now: i64,
    ) -> TransitionOutcome<Vec<AvatarKey>> {
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        let mut seen = BTreeSet::new();
        let mut original: Vec<AvatarKey> = Vec::with_capacity(keys.len());
        let mut normalized: Vec<(String, &'static str, String)> = Vec::with_capacity(keys.len());
        for key in keys {
            let (integration, kind, identity) = key_parts(key)?;
            if seen.insert((integration.clone(), kind, identity.clone())) {
                original.push(key.clone());
                normalized.push((integration, kind, identity));
            }
        }
        let text_org = org.to_string();
        self.0.read(move |conn| {
            let mut found: BTreeMap<(String, String, String), AvatarStateRow> = BTreeMap::new();
            for chunk in normalized.chunks(200) {
                let mut sql = String::from(
                    "SELECT integration_id, kind, identity_key, state, version, sha256, mime,
                            fetched_at, valid_until, refresh_after, next_attempt_at, lease_until
                       FROM contact_avatars
                      WHERE org_id = ?1 AND (integration_id, kind, identity_key) IN (",
                );
                let mut values: Vec<String> = vec![text_org.clone()];
                for (index, (integration, kind, identity)) in chunk.iter().enumerate() {
                    if index > 0 {
                        sql.push(',');
                    }
                    let base = values.len() + 1;
                    sql.push_str(&format!(
                        "(?{base},?{next},?{after})",
                        next = base + 1,
                        after = base + 2
                    ));
                    values.push(integration.clone());
                    values.push((*kind).to_owned());
                    values.push(identity.clone());
                }
                sql.push(')');
                let mapped = {
                    let mut statement = conn.prepare(&sql)?;
                    let rows = statement.query_map(
                        params_from_iter(values.iter().map(String::as_str)),
                        |row| {
                            Ok((
                                (
                                    row.get::<_, String>(0)?,
                                    row.get::<_, String>(1)?,
                                    row.get::<_, String>(2)?,
                                ),
                                AvatarStateRow {
                                    state: row.get(3)?,
                                    version: row.get(4)?,
                                    sha256: row.get(5)?,
                                    mime: row.get(6)?,
                                    fetched_at: row.get(7)?,
                                    valid_until: row.get(8)?,
                                    refresh_after: row.get(9)?,
                                    next_attempt_at: row.get(10)?,
                                    lease_until: row.get(11)?,
                                },
                            ))
                        },
                    )?;
                    let mut collected = Vec::new();
                    for row in rows {
                        collected.push(row?);
                    }
                    collected
                };
                for (key, state) in mapped {
                    found.insert(key, state);
                }
            }
            let mut due = Vec::new();
            for (key, (integration, kind, identity)) in original.iter().zip(normalized.iter()) {
                let found_key = (integration.clone(), (*kind).to_owned(), identity.clone());
                let needs = match found.get(&found_key) {
                    Some(row) => row_needs_refresh(row, now),
                    None => true,
                };
                if needs {
                    due.push(key.clone());
                }
            }
            Ok(due)
        })
    }

    pub fn claim(&self, org: OrgId, key: &AvatarKey, now: i64) -> TransitionOutcome<bool> {
        let (integration, kind, identity) = key_parts(key)?;
        let text_org = org.to_string();
        self.0.write(move |conn| {
            let lease_until = now.saturating_add(AVATAR_LEASE_MS);
            let changed = conn
                .execute(
                    "UPDATE contact_avatars
                        SET lease_until = ?5, updated_at = ?6
                      WHERE org_id = ?1 AND integration_id = ?2 AND kind = ?3
                        AND identity_key = ?4
                        AND (lease_until IS NULL OR lease_until <= ?6)",
                    params![&text_org, &integration, kind, &identity, lease_until, now],
                )
                .map_err(StoreError::from)?;
            if changed > 0 {
                return Ok(true);
            }
            let exists: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM contact_avatars
                      WHERE org_id = ?1 AND integration_id = ?2 AND kind = ?3
                        AND identity_key = ?4",
                    params![&text_org, &integration, kind, &identity],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            if exists.is_some() {
                return Ok(false);
            }
            let inserted = conn
                .execute(
                    "INSERT INTO contact_avatars
                        (org_id, integration_id, kind, identity_key, state, failures,
                         lease_until, requested_at, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, 'failed', 0, ?5, ?6, ?6, ?6)",
                    params![&text_org, &integration, kind, &identity, lease_until, now],
                )
                .map_err(|error| StoreError::from_write("integration_id", error))?;
            Ok(inserted > 0)
        })
    }

    pub fn record_ready(
        &self,
        org: OrgId,
        key: &AvatarKey,
        image: &AvatarImage<'_>,
        ages: AvatarAges,
        now: i64,
    ) -> TransitionOutcome<AvatarChange> {
        validate_image(image)?;
        let (integration, kind, identity) = key_parts(key)?;
        let ages = ages.normalized();
        let text_org = org.to_string();
        let version = image.sha256[..16].to_owned();
        let valid_until = now.saturating_add(i64::from(ages.max_age_days) * DAY_MS);
        let refresh_after = now.saturating_add(i64::from(ages.refresh_after_days) * DAY_MS);
        let sha256 = image.sha256.to_owned();
        let mime = image.mime.to_owned();
        let size_bytes = i64::try_from(image.size_bytes).map_err(|_| {
            StoreError::Domain(DomainError::Validation {
                field: "size_bytes",
                reason: "value outside the supported range".to_owned(),
            })
        })?;
        let width = i64::from(image.width);
        let height = i64::from(image.height);
        let source = image.source.as_text();
        let is_contact = key.kind == AvatarKind::Contact;
        self.0.write(move |conn| {
            let previous: Option<(Option<String>, Option<String>)> = conn
                .query_row(
                    "SELECT sha256, version FROM contact_avatars
                      WHERE org_id = ?1 AND integration_id = ?2 AND kind = ?3
                        AND identity_key = ?4",
                    params![&text_org, &integration, kind, &identity],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(StoreError::from)?;
            let exists = previous.is_some();
            let same_bytes = previous.as_ref().is_some_and(|(sha, old_version)| {
                sha.as_deref() == Some(sha256.as_str())
                    && old_version
                        .as_deref()
                        .is_some_and(|value| !value.is_empty())
            });
            if same_bytes {
                conn.execute(
                    "UPDATE contact_avatars
                        SET state = 'ready', mime = ?5, size_bytes = ?6, width = ?7,
                            height = ?8, source = ?9, fetched_at = ?10, valid_until = ?11,
                            refresh_after = ?12, next_attempt_at = NULL, failures = 0,
                            last_error = NULL, lease_until = NULL, updated_at = ?10
                      WHERE org_id = ?1 AND integration_id = ?2 AND kind = ?3
                        AND identity_key = ?4",
                    params![
                        &text_org,
                        &integration,
                        kind,
                        &identity,
                        &mime,
                        size_bytes,
                        width,
                        height,
                        source,
                        now,
                        valid_until,
                        refresh_after
                    ],
                )
                .map_err(StoreError::from)?;
                return Ok(AvatarChange::Same);
            }
            if exists {
                conn.execute(
                    "UPDATE contact_avatars
                        SET state = 'ready', sha256 = ?5, mime = ?6, size_bytes = ?7,
                            width = ?8, height = ?9, version = ?10, source = ?11,
                            fetched_at = ?12, valid_until = ?13, refresh_after = ?14,
                            next_attempt_at = NULL, failures = 0, last_error = NULL,
                            lease_until = NULL, updated_at = ?12
                      WHERE org_id = ?1 AND integration_id = ?2 AND kind = ?3
                        AND identity_key = ?4",
                    params![
                        &text_org,
                        &integration,
                        kind,
                        &identity,
                        &sha256,
                        &mime,
                        size_bytes,
                        width,
                        height,
                        &version,
                        source,
                        now,
                        valid_until,
                        refresh_after
                    ],
                )
                .map_err(StoreError::from)?;
            } else {
                conn.execute(
                    "INSERT INTO contact_avatars
                        (org_id, integration_id, kind, identity_key, state, sha256, mime,
                         size_bytes, width, height, version, source, fetched_at, valid_until,
                         refresh_after, next_attempt_at, failures, last_error, lease_until,
                         requested_at, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, 'ready', ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12,
                             ?13, ?14, NULL, 0, NULL, NULL, ?12, ?12, ?12)",
                    params![
                        &text_org,
                        &integration,
                        kind,
                        &identity,
                        &sha256,
                        &mime,
                        size_bytes,
                        width,
                        height,
                        &version,
                        source,
                        now,
                        valid_until,
                        refresh_after
                    ],
                )
                .map_err(StoreError::from)?;
            }
            if is_contact {
                publish_avatar_event(
                    conn,
                    &text_org,
                    &integration,
                    &identity,
                    Some(&version),
                    now,
                )?;
            }
            Ok(AvatarChange::Changed)
        })
    }

    pub fn record_absent(
        &self,
        org: OrgId,
        key: &AvatarKey,
        ages: AvatarAges,
        now: i64,
    ) -> TransitionOutcome<AvatarChange> {
        let (integration, kind, identity) = key_parts(key)?;
        let ages = ages.normalized();
        let text_org = org.to_string();
        let absent_until = now.saturating_add(i64::from(ages.absent_days) * DAY_MS);
        let is_contact = key.kind == AvatarKind::Contact;
        self.0.write(move |conn| {
            let previous_version: Option<Option<String>> = conn
                .query_row(
                    "SELECT version FROM contact_avatars
                      WHERE org_id = ?1 AND integration_id = ?2 AND kind = ?3
                        AND identity_key = ?4",
                    params![&text_org, &integration, kind, &identity],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            let exists = previous_version.is_some();
            let changed = previous_version
                .flatten()
                .is_some_and(|version| !version.is_empty());
            if exists {
                conn.execute(
                    "UPDATE contact_avatars
                        SET state = 'absent', sha256 = NULL, mime = NULL, size_bytes = NULL,
                            width = NULL, height = NULL, version = NULL, source = NULL,
                            fetched_at = NULL, valid_until = ?5, refresh_after = NULL,
                            next_attempt_at = ?5, failures = 0, last_error = NULL,
                            lease_until = NULL, updated_at = ?6
                      WHERE org_id = ?1 AND integration_id = ?2 AND kind = ?3
                        AND identity_key = ?4",
                    params![&text_org, &integration, kind, &identity, absent_until, now],
                )
                .map_err(StoreError::from)?;
            } else {
                conn.execute(
                    "INSERT INTO contact_avatars
                        (org_id, integration_id, kind, identity_key, state, valid_until,
                         next_attempt_at, failures, lease_until, requested_at, created_at,
                         updated_at)
                     VALUES (?1, ?2, ?3, ?4, 'absent', ?5, ?5, 0, NULL, ?6, ?6, ?6)",
                    params![&text_org, &integration, kind, &identity, absent_until, now],
                )
                .map_err(StoreError::from)?;
            }
            if is_contact && changed {
                publish_avatar_event(conn, &text_org, &integration, &identity, None, now)?;
            }
            Ok(if changed {
                AvatarChange::Changed
            } else {
                AvatarChange::Same
            })
        })
    }

    pub fn record_failed(
        &self,
        org: OrgId,
        key: &AvatarKey,
        error: &str,
        now: i64,
    ) -> TransitionOutcome<AvatarFailure> {
        let (integration, kind, identity) = key_parts(key)?;
        let text_org = org.to_string();
        let error: String = error.trim().chars().take(255).collect();
        let error = if error.is_empty() {
            "unknown".to_owned()
        } else {
            error
        };
        self.0.write(move |conn| {
            let previous_failures: Option<i64> = conn
                .query_row(
                    "SELECT failures FROM contact_avatars
                      WHERE org_id = ?1 AND integration_id = ?2 AND kind = ?3
                        AND identity_key = ?4",
                    params![&text_org, &integration, kind, &identity],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            let failures = previous_failures.unwrap_or(0).max(0).saturating_add(1);
            let failures_u32 = u32::try_from(failures).unwrap_or(u32::MAX);
            let slot = usize::try_from(failures_u32.saturating_sub(1))
                .unwrap_or(0)
                .min(AVATAR_FAILURE_BACKOFF_MS.len() - 1);
            let next_attempt_at = now.saturating_add(AVATAR_FAILURE_BACKOFF_MS[slot]);
            if previous_failures.is_some() {
                conn.execute(
                    "UPDATE contact_avatars
                        SET state = 'failed', failures = ?5, next_attempt_at = ?6,
                            last_error = ?7, lease_until = NULL, updated_at = ?8
                      WHERE org_id = ?1 AND integration_id = ?2 AND kind = ?3
                        AND identity_key = ?4",
                    params![
                        &text_org,
                        &integration,
                        kind,
                        &identity,
                        i64::from(failures_u32),
                        next_attempt_at,
                        &error,
                        now
                    ],
                )
                .map_err(StoreError::from)?;
            } else {
                conn.execute(
                    "INSERT INTO contact_avatars
                        (org_id, integration_id, kind, identity_key, state, next_attempt_at,
                         failures, last_error, lease_until, requested_at, created_at,
                         updated_at)
                     VALUES (?1, ?2, ?3, ?4, 'failed', ?5, 1, ?6, NULL, ?7, ?7, ?7)",
                    params![
                        &text_org,
                        &integration,
                        kind,
                        &identity,
                        next_attempt_at,
                        &error,
                        now
                    ],
                )
                .map_err(StoreError::from)?;
            }
            Ok(AvatarFailure {
                failures: failures_u32,
                next_attempt_at,
            })
        })
    }

    pub fn touch_requested(
        &self,
        org: OrgId,
        key: &AvatarKey,
        now: i64,
    ) -> TransitionOutcome<bool> {
        let (integration, kind, identity) = key_parts(key)?;
        let text_org = org.to_string();
        self.0.write(move |conn| {
            let changed = conn
                .execute(
                    "UPDATE contact_avatars
                        SET requested_at = ?5, updated_at = ?5
                      WHERE org_id = ?1 AND integration_id = ?2 AND kind = ?3
                        AND identity_key = ?4",
                    params![&text_org, &integration, kind, &identity, now],
                )
                .map_err(StoreError::from)?;
            Ok(changed > 0)
        })
    }

    pub fn touch_requested_many(
        &self,
        org: OrgId,
        keys: &[AvatarKey],
        now: i64,
    ) -> TransitionOutcome<u64> {
        if keys.is_empty() {
            return Ok(0);
        }
        let mut seen = BTreeSet::new();
        let mut normalized: Vec<(String, &'static str, String)> = Vec::new();
        for key in keys {
            let (integration, kind, identity) = key_parts(key)?;
            if seen.insert((integration.clone(), kind, identity.clone())) {
                normalized.push((integration, kind, identity));
            }
        }
        let text_org = org.to_string();
        self.0.write(move |conn| {
            let mut total = 0u64;
            for chunk in normalized.chunks(200) {
                let mut sql = String::from(
                    "UPDATE contact_avatars
                        SET requested_at = ?2, updated_at = ?2
                      WHERE org_id = ?1 AND (integration_id, kind, identity_key) IN (",
                );
                let mut values: Vec<String> = vec![text_org.clone(), now.to_string()];
                for (index, (integration, kind, identity)) in chunk.iter().enumerate() {
                    if index > 0 {
                        sql.push(',');
                    }
                    let base = values.len() + 1;
                    sql.push_str(&format!(
                        "(?{base},?{next},?{after})",
                        next = base + 1,
                        after = base + 2
                    ));
                    values.push(integration.clone());
                    values.push((*kind).to_owned());
                    values.push(identity.clone());
                }
                sql.push(')');
                let changed = conn
                    .execute(&sql, params_from_iter(values.iter().map(String::as_str)))
                    .map_err(StoreError::from)?;
                total += changed as u64;
            }
            Ok(total)
        })
    }

    pub fn conversations_for_event(
        &self,
        org: OrgId,
        integration: IntegrationId,
        peer: &str,
    ) -> TransitionOutcome<Vec<ConversationId>> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        let peer = peer.to_owned();
        if peer.trim().is_empty() {
            return Ok(Vec::new());
        }
        let ids = self.0.read(move |conn| {
            conversations_for_event_in(conn, &text_org, &text_integration, &peer, now)
        })?;
        ids.into_iter()
            .map(|id| id.parse::<ConversationId>().map_err(StoreError::from))
            .collect()
    }

    pub fn delete_for(
        &self,
        org: OrgId,
        integration: Option<IntegrationId>,
    ) -> TransitionOutcome<AvatarDeletion> {
        let text_org = org.to_string();
        let integration = integration.map(|id| id.to_string());
        self.0.write(move |conn| {
            let matching = purge_matching(conn, &text_org, integration.as_deref())?;
            let remaining = purge_remaining_hashes(conn, &text_org, integration.as_deref())?;
            if let Some(integration) = integration {
                conn.execute(
                    "DELETE FROM contact_avatars WHERE org_id = ?1 AND integration_id = ?2",
                    params![&text_org, &integration],
                )
                .map_err(StoreError::from)?;
            } else {
                conn.execute(
                    "DELETE FROM contact_avatars WHERE org_id = ?1",
                    params![&text_org],
                )
                .map_err(StoreError::from)?;
            }
            let hashes = matching
                .hashes
                .into_iter()
                .filter(|sha256| !remaining.contains(sha256))
                .collect();
            Ok(AvatarDeletion {
                entries: matching.entries,
                hashes,
            })
        })
    }

    pub fn preview_delete(
        &self,
        org: OrgId,
        integration: Option<IntegrationId>,
    ) -> TransitionOutcome<AvatarDeletion> {
        let text_org = org.to_string();
        let integration = integration.map(|id| id.to_string());
        self.0.read(move |conn| {
            let matching = purge_matching(conn, &text_org, integration.as_deref())?;
            let remaining = purge_remaining_hashes(conn, &text_org, integration.as_deref())?;
            let hashes = matching
                .hashes
                .into_iter()
                .filter(|sha256| !remaining.contains(sha256))
                .collect();
            Ok(AvatarDeletion {
                entries: matching.entries,
                hashes,
            })
        })
    }

    pub fn referenced_hashes(&self, org: OrgId) -> TransitionOutcome<Vec<String>> {
        let text_org = org.to_string();
        self.0
            .read(move |conn| Ok(referenced_hashes_in(conn, &text_org)?.into_iter().collect()))
    }

    pub fn referenced_hashes_after_sweep(&self, org: OrgId) -> TransitionOutcome<Vec<String>> {
        let now = self.0.now();
        let cutoff = now.saturating_sub(AVATAR_SWEEP_EXPIRED_MS);
        let text_org = org.to_string();
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT DISTINCT sha256 FROM contact_avatars
                  WHERE org_id = ?1 AND sha256 IS NOT NULL
                    AND NOT ({AVATAR_VANISHED_INTEGRATION})
                    AND NOT ({AVATAR_WITHOUT_CONVERSATION})
                    AND NOT (valid_until IS NOT NULL AND valid_until <= ?2)
                  ORDER BY sha256"
            ))?;
            let rows =
                statement.query_map(params![text_org, cutoff], |row| row.get::<_, String>(0))?;
            let mut hashes = Vec::new();
            for row in rows {
                hashes.push(row?);
            }
            Ok(hashes)
        })
    }

    pub fn usage(&self, org: Option<OrgId>) -> TransitionOutcome<AvatarUsage> {
        let text_org = org.map(|id| id.to_string());
        self.0.read(move |conn| {
            let (entries, bytes): (i64, i64) = match text_org.as_deref() {
                Some(org) => conn.query_row(
                    "SELECT count(*),
                            COALESCE(SUM(CASE WHEN sha256 IS NOT NULL
                                              THEN COALESCE(size_bytes, 0) ELSE 0 END), 0)
                       FROM contact_avatars WHERE org_id = ?1",
                    params![org],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?,
                None => conn.query_row(
                    "SELECT count(*),
                            COALESCE(SUM(CASE WHEN sha256 IS NOT NULL
                                              THEN COALESCE(size_bytes, 0) ELSE 0 END), 0)
                       FROM contact_avatars",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?,
            };
            Ok(AvatarUsage {
                entries: u64::try_from(entries).unwrap_or(0),
                bytes: u64::try_from(bytes).unwrap_or(0),
            })
        })
    }

    pub fn enforce_quota(&self, limits: &AvatarLimits) -> TransitionOutcome<AvatarEviction> {
        let limits = *limits;
        self.0.write(move |conn| {
            let mut report = AvatarEviction::default();
            let mut candidates = Vec::new();
            loop {
                let over: Option<(String, i64, i64)> = conn
                    .query_row(
                        "SELECT org_id, count(*),
                                COALESCE(SUM(CASE WHEN sha256 IS NOT NULL
                                                  THEN COALESCE(size_bytes, 0) ELSE 0 END), 0)
                           FROM contact_avatars
                          GROUP BY org_id
                         HAVING count(*) > ?1
                             OR COALESCE(SUM(CASE WHEN sha256 IS NOT NULL
                                                  THEN COALESCE(size_bytes, 0) ELSE 0 END), 0) > ?2
                          ORDER BY org_id
                          LIMIT 1",
                        params![
                            i64::try_from(limits.per_org_entries).unwrap_or(i64::MAX),
                            i64::try_from(limits.per_org_bytes).unwrap_or(i64::MAX)
                        ],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                    )
                    .optional()
                    .map_err(StoreError::from)?;
                let Some((org, entries, _bytes)) = over else {
                    break;
                };
                let entries_over = u64::try_from(entries).unwrap_or(0) > limits.per_org_entries;
                let sql = if entries_over {
                    "SELECT integration_id, kind, identity_key, sha256
                       FROM contact_avatars
                      WHERE org_id = ?1
                      ORDER BY requested_at ASC, created_at ASC, integration_id ASC,
                               kind ASC, identity_key ASC
                      LIMIT 1"
                } else {
                    "SELECT integration_id, kind, identity_key, sha256
                       FROM contact_avatars
                      WHERE org_id = ?1 AND sha256 IS NOT NULL
                      ORDER BY requested_at ASC, created_at ASC, integration_id ASC,
                               kind ASC, identity_key ASC
                      LIMIT 1"
                };
                let victim: Option<(String, String, String, Option<String>)> = conn
                    .query_row(sql, params![&org], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                    })
                    .optional()
                    .map_err(StoreError::from)?;
                let Some((integration, kind, identity, sha256)) = victim else {
                    break;
                };
                let removed = conn
                    .execute(
                        "DELETE FROM contact_avatars
                          WHERE org_id = ?1 AND integration_id = ?2 AND kind = ?3
                            AND identity_key = ?4",
                        params![&org, &integration, &kind, &identity],
                    )
                    .map_err(StoreError::from)?;
                if removed == 0 {
                    break;
                }
                report.entries += removed as u64;
                if let (Some(sha256), Ok(org_id)) = (sha256, org.parse::<OrgId>()) {
                    candidates.push(AvatarStoredHash { org_id, sha256 });
                }
            }
            loop {
                let total_bytes: i64 = conn.query_row(
                    "SELECT COALESCE(SUM(CASE WHEN sha256 IS NOT NULL
                                              THEN COALESCE(size_bytes, 0) ELSE 0 END), 0)
                       FROM contact_avatars",
                    [],
                    |row| row.get(0),
                )?;
                if u64::try_from(total_bytes).unwrap_or(0) <= limits.total_bytes {
                    break;
                }
                let victim: Option<(String, String, String, String, Option<String>)> = conn
                    .query_row(
                        "SELECT org_id, integration_id, kind, identity_key, sha256
                           FROM contact_avatars
                          WHERE sha256 IS NOT NULL
                          ORDER BY requested_at ASC, created_at ASC, org_id ASC,
                                   integration_id ASC, kind ASC, identity_key ASC
                          LIMIT 1",
                        [],
                        |row| {
                            Ok((
                                row.get(0)?,
                                row.get(1)?,
                                row.get(2)?,
                                row.get(3)?,
                                row.get(4)?,
                            ))
                        },
                    )
                    .optional()
                    .map_err(StoreError::from)?;
                let Some((org, integration, kind, identity, sha256)) = victim else {
                    break;
                };
                let removed = conn
                    .execute(
                        "DELETE FROM contact_avatars
                          WHERE org_id = ?1 AND integration_id = ?2 AND kind = ?3
                            AND identity_key = ?4",
                        params![&org, &integration, &kind, &identity],
                    )
                    .map_err(StoreError::from)?;
                if removed == 0 {
                    break;
                }
                report.entries += removed as u64;
                if let (Some(sha256), Ok(org_id)) = (sha256, org.parse::<OrgId>()) {
                    candidates.push(AvatarStoredHash { org_id, sha256 });
                }
            }
            let mut remaining: BTreeMap<OrgId, BTreeSet<String>> = BTreeMap::new();
            for candidate in candidates {
                if let std::collections::btree_map::Entry::Vacant(entry) =
                    remaining.entry(candidate.org_id)
                {
                    let hashes = referenced_hashes_in(conn, &candidate.org_id.to_string())?;
                    entry.insert(hashes);
                }
                if remaining
                    .get(&candidate.org_id)
                    .is_some_and(|hashes| hashes.contains(&candidate.sha256))
                {
                    continue;
                }
                if report
                    .hashes
                    .iter()
                    .any(|item| item.org_id == candidate.org_id && item.sha256 == candidate.sha256)
                {
                    continue;
                }
                report.hashes.push(candidate);
            }
            Ok(report)
        })
    }

    pub fn sweep_entries(&self, apply: bool) -> TransitionOutcome<AvatarSweepCounts> {
        let now = self.0.now();
        let expired_cutoff = now.saturating_sub(AVATAR_SWEEP_EXPIRED_MS);
        self.0.write(move |conn| {
            conn.execute_batch("SAVEPOINT poph_avatar_sweep")?;
            let result = sweep_in(conn, expired_cutoff);
            match result {
                Ok(counts) if apply => {
                    conn.execute_batch("RELEASE poph_avatar_sweep")?;
                    Ok(counts)
                }
                Ok(counts) => {
                    conn.execute_batch("ROLLBACK TO poph_avatar_sweep; RELEASE poph_avatar_sweep")?;
                    Ok(counts)
                }
                Err(error) => {
                    let _ = conn
                        .execute_batch("ROLLBACK TO poph_avatar_sweep; RELEASE poph_avatar_sweep");
                    Err(error)
                }
            }
        })
    }
}

fn read_state_row(
    conn: &Connection,
    org: &str,
    integration: &str,
    kind: &str,
    identity: &str,
) -> TransitionOutcome<Option<AvatarStateRow>> {
    conn.query_row(
        "SELECT state, version, sha256, mime, fetched_at, valid_until, refresh_after,
                next_attempt_at, lease_until
           FROM contact_avatars
          WHERE org_id = ?1 AND integration_id = ?2 AND kind = ?3 AND identity_key = ?4",
        params![org, integration, kind, identity],
        |row| {
            Ok(AvatarStateRow {
                state: row.get(0)?,
                version: row.get(1)?,
                sha256: row.get(2)?,
                mime: row.get(3)?,
                fetched_at: row.get(4)?,
                valid_until: row.get(5)?,
                refresh_after: row.get(6)?,
                next_attempt_at: row.get(7)?,
                lease_until: row.get(8)?,
            })
        },
    )
    .optional()
    .map_err(StoreError::from)
}

fn row_needs_refresh(row: &AvatarStateRow, now: i64) -> bool {
    if row.lease_until.is_some_and(|lease| lease > now) {
        return false;
    }
    match row.state.as_str() {
        "ready" => {
            let servable = servable(
                row.version.as_deref(),
                row.sha256.as_deref(),
                row.fetched_at,
                row.valid_until,
                now,
            );
            !servable || row.refresh_after.is_none_or(|after| now >= after)
        }
        "absent" => row.valid_until.is_none_or(|until| now >= until),
        "failed" => row.next_attempt_at.is_none_or(|attempt| now >= attempt),
        _ => true,
    }
}

fn row_entry(row: &AvatarStateRow, now: i64) -> Option<AvatarEntry> {
    if !matches!(row.state.as_str(), "ready" | "failed") {
        return None;
    }
    if !servable(
        row.version.as_deref(),
        row.sha256.as_deref(),
        row.fetched_at,
        row.valid_until,
        now,
    ) {
        return None;
    }
    let version = row.version.clone()?;
    let sha256 = row.sha256.clone()?;
    let mime = row.mime.clone().filter(|value| !value.trim().is_empty())?;
    let valid_until = row.valid_until?;
    Some(AvatarEntry {
        version,
        sha256,
        mime,
        valid_until,
    })
}

fn referenced_hashes_in(conn: &Connection, org: &str) -> TransitionOutcome<BTreeSet<String>> {
    let mut statement = conn.prepare(
        "SELECT DISTINCT sha256 FROM contact_avatars
          WHERE org_id = ?1 AND sha256 IS NOT NULL",
    )?;
    let rows = statement.query_map(params![org], |row| row.get::<_, String>(0))?;
    let mut hashes = BTreeSet::new();
    for row in rows {
        hashes.insert(row?);
    }
    Ok(hashes)
}

fn purge_matching(
    conn: &Connection,
    org: &str,
    integration: Option<&str>,
) -> TransitionOutcome<AvatarDeletion> {
    let (entries, mut hashes): (i64, Vec<String>) = match integration {
        Some(integration) => {
            let entries = conn.query_row(
                "SELECT count(*) FROM contact_avatars WHERE org_id = ?1 AND integration_id = ?2",
                params![org, integration],
                |row| row.get(0),
            )?;
            let mut statement = conn.prepare(
                "SELECT DISTINCT sha256 FROM contact_avatars
                  WHERE org_id = ?1 AND integration_id = ?2 AND sha256 IS NOT NULL
                  ORDER BY sha256",
            )?;
            let rows =
                statement.query_map(params![org, integration], |row| row.get::<_, String>(0))?;
            let mut values = Vec::new();
            for row in rows {
                values.push(row?);
            }
            (entries, values)
        }
        None => {
            let entries = conn.query_row(
                "SELECT count(*) FROM contact_avatars WHERE org_id = ?1",
                params![org],
                |row| row.get(0),
            )?;
            let mut statement = conn.prepare(
                "SELECT DISTINCT sha256 FROM contact_avatars
                  WHERE org_id = ?1 AND sha256 IS NOT NULL ORDER BY sha256",
            )?;
            let rows = statement.query_map(params![org], |row| row.get::<_, String>(0))?;
            let mut values = Vec::new();
            for row in rows {
                values.push(row?);
            }
            (entries, values)
        }
    };
    hashes.sort();
    hashes.dedup();
    Ok(AvatarDeletion {
        entries: u64::try_from(entries).unwrap_or(0),
        hashes,
    })
}

fn purge_remaining_hashes(
    conn: &Connection,
    org: &str,
    integration: Option<&str>,
) -> TransitionOutcome<BTreeSet<String>> {
    let mut hashes = BTreeSet::new();
    if let Some(integration) = integration {
        let mut statement = conn.prepare(
            "SELECT DISTINCT sha256 FROM contact_avatars
              WHERE org_id = ?1 AND integration_id <> ?2 AND sha256 IS NOT NULL",
        )?;
        let rows = statement.query_map(params![org, integration], |row| row.get::<_, String>(0))?;
        for row in rows {
            hashes.insert(row?);
        }
    }
    Ok(hashes)
}

fn key_parts(key: &AvatarKey) -> TransitionOutcome<(String, &'static str, String)> {
    if key.identity_key.trim().is_empty() {
        return Err(StoreError::Domain(DomainError::Validation {
            field: "identity_key",
            reason: "the value cannot be empty".to_owned(),
        }));
    }
    Ok((
        key.integration_id.to_string(),
        key.kind.as_text(),
        key.identity_key.clone(),
    ))
}

fn validate_image(image: &AvatarImage<'_>) -> TransitionOutcome<()> {
    if image.sha256.len() != 64
        || !image
            .sha256
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(StoreError::Domain(DomainError::Validation {
            field: "sha256",
            reason: "use 64 lowercase hexadecimal characters".to_owned(),
        }));
    }
    if image.mime.trim().is_empty() || image.mime.len() > 128 {
        return Err(StoreError::Domain(DomainError::Validation {
            field: "mime",
            reason: "inform a non-empty MIME type".to_owned(),
        }));
    }
    if image.size_bytes == 0 || i64::try_from(image.size_bytes).is_err() {
        return Err(StoreError::Domain(DomainError::Validation {
            field: "size_bytes",
            reason: "inform a positive size".to_owned(),
        }));
    }
    if image.width == 0 || image.height == 0 {
        return Err(StoreError::Domain(DomainError::Validation {
            field: "dimensions",
            reason: "width and height must be positive".to_owned(),
        }));
    }
    Ok(())
}

fn servable(
    version: Option<&str>,
    sha256: Option<&str>,
    fetched_at: Option<i64>,
    valid_until: Option<i64>,
    now: i64,
) -> bool {
    let (Some(version), Some(sha256), Some(fetched_at), Some(valid_until)) =
        (version, sha256, fetched_at, valid_until)
    else {
        return false;
    };
    !version.is_empty()
        && !sha256.is_empty()
        && valid_until > now
        && fetched_at <= now.saturating_add(AVATAR_CLOCK_SKEW_MS)
        && fetched_at > now.saturating_sub(HARD_MAX_AGE_MS)
}

fn conversations_for_event_in(
    conn: &Connection,
    org: &str,
    integration: &str,
    peer: &str,
    now: i64,
) -> TransitionOutcome<Vec<String>> {
    let cutoff = now.saturating_sub(AVATAR_EVENT_WINDOW_MS);
    let limit = i64::try_from(AVATAR_EVENT_LIMIT).unwrap_or(i64::MAX);
    let mut statement = conn.prepare(
        "SELECT id FROM conversations
          WHERE org_id = ?1 AND integration_id = ?2 AND channel = 'whatsapp'
            AND external_peer = ?3
            AND status IN ('open', 'transferred')
            AND updated_at >= ?4
          ORDER BY updated_at DESC, id DESC
          LIMIT ?5",
    )?;
    let rows = statement.query_map(params![org, integration, peer, cutoff, limit], |row| {
        column_id::<ConversationId>(row, 0).map(|id| id.to_string())
    })?;
    let mut conversations = Vec::new();
    for row in rows {
        conversations.push(row?);
    }
    Ok(conversations)
}

fn publish_avatar_event(
    conn: &Connection,
    org: &str,
    integration: &str,
    identity_key: &str,
    version: Option<&str>,
    now: i64,
) -> TransitionOutcome<()> {
    let conversations = conversations_for_event_in(conn, org, integration, identity_key, now)?;
    if conversations.is_empty() {
        return Ok(());
    }
    let payload = serde_json::json!({
        "kind": "contact",
        "version": version,
    })
    .to_string();
    for conversation in conversations {
        write_org_event(
            conn,
            org,
            Some(&conversation),
            EVENT_CONVERSATION_AVATAR,
            &payload,
            now,
        )?;
    }
    Ok(())
}

fn sweep_in(conn: &Connection, expired_cutoff: i64) -> TransitionOutcome<AvatarSweepCounts> {
    let vanished_integrations = conn
        .execute(
            &format!("DELETE FROM contact_avatars WHERE {AVATAR_VANISHED_INTEGRATION}"),
            [],
        )
        .map_err(StoreError::from)? as u64;
    let without_conversation = conn
        .execute(
            &format!("DELETE FROM contact_avatars WHERE {AVATAR_WITHOUT_CONVERSATION}"),
            [],
        )
        .map_err(StoreError::from)? as u64;
    let expired = conn
        .execute(
            "DELETE FROM contact_avatars
              WHERE valid_until IS NOT NULL AND valid_until <= ?1",
            params![expired_cutoff],
        )
        .map_err(StoreError::from)? as u64;
    Ok(AvatarSweepCounts {
        vanished_integrations,
        without_conversation,
        expired,
    })
}
