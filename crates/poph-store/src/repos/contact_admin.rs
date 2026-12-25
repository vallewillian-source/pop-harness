use std::collections::{BTreeMap, BTreeSet};

use poph_types::{DomainError, IntegrationId, OrgId};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::Store;
use crate::contact_names::{is_excluded_external_key, normalize_key};
use crate::error::{StoreError, TransitionOutcome};

use super::contacts::{InboundContact, record_inbound};
use super::{belongs, refresh_org_contact};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BackfillReport {
    pub peers: usize,
    pub channel_created: usize,
    pub channel_existing: usize,
    pub org_changed: usize,
    pub paused_integrations: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PurgeReport {
    pub channel_contacts: usize,
    pub org_contacts: usize,
    pub org_origins: usize,
    pub saved_names: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContactPurgeSelector {
    Org,
    Integration(IntegrationId),
    Contact(String),
}

pub struct ContactAdmin<'a>(pub(crate) &'a Store);

impl Store {
    pub fn contact_admin(&self) -> ContactAdmin<'_> {
        ContactAdmin(self)
    }
}

struct Candidate {
    integration: String,
    peer: String,
    name: Option<String>,
    first: i64,
    last: i64,
    last_for_name: i64,
}

fn integration_not_found(integration: &str) -> StoreError {
    StoreError::Domain(DomainError::NotFound {
        entity: "integration",
        id: integration.to_owned(),
    })
}

fn line_phone(conn: &Connection, org: &str, integration: &str) -> Option<String> {
    conn.query_row(
        "SELECT CASE WHEN json_valid(config_json)
                          AND json_type(config_json, '$.phone') = 'text'
                     THEN trim(json_extract(config_json, '$.phone')) END
           FROM integrations WHERE org_id = ?1 AND id = ?2",
        params![org, integration],
        |row| row.get::<_, Option<String>>(0),
    )
    .optional()
    .ok()
    .flatten()
    .flatten()
    .filter(|value| !value.is_empty())
}

fn peer_identity(peer: &str) -> (Option<String>, Option<String>) {
    let trimmed = peer.trim();
    if trimmed.is_empty() {
        return (None, None);
    }
    let lid = trimmed.ends_with("@lid").then(|| trimmed.to_owned());
    if trimmed.chars().all(|character| character.is_ascii_digit()) {
        (Some(trimmed.to_owned()), lid)
    } else {
        (None, lid)
    }
}

fn same_line_number(phone: Option<&str>, line_phone: Option<&str>) -> bool {
    let (Some(phone), Some(line_phone)) = (phone, line_phone) else {
        return false;
    };
    let phone: String = phone.chars().filter(char::is_ascii_digit).collect();
    let line_phone: String = line_phone.chars().filter(char::is_ascii_digit).collect();
    !phone.is_empty() && phone == line_phone
}

fn scan_candidates(
    conn: &Connection,
    org: &str,
    integration: Option<&str>,
) -> TransitionOutcome<(Vec<Candidate>, usize)> {
    let mut sql = String::from(
        "SELECT c.integration_id, c.external_peer, c.client_name,
                MIN(m.created_at), MAX(m.created_at)
           FROM conversations c
           JOIN messages m
             ON m.org_id = c.org_id
            AND m.conversation_id = c.id
            AND m.direction = 'in'
           JOIN integrations i
             ON i.org_id = c.org_id
            AND i.id = c.integration_id
          WHERE c.org_id = ?1
            AND c.integration_id IS NOT NULL
            AND c.external_peer IS NOT NULL
            AND trim(c.external_peer) <> ''
            AND lower(trim(c.channel)) = 'whatsapp'
            AND lower(trim(i.kind)) = 'whatsapp'",
    );
    if integration.is_some() {
        sql.push_str("\n            AND c.integration_id = ?2");
    }
    sql.push_str("\n          GROUP BY c.integration_id, c.external_peer");
    let mut statement = conn.prepare(&sql)?;
    type Scanned = (String, String, Option<String>, i64, i64);
    fn scanned_row(row: &Row<'_>) -> rusqlite::Result<Scanned> {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, i64>(3)?,
            row.get::<_, i64>(4)?,
        ))
    }
    let rows = match integration {
        Some(integration) => statement.query_map(params![org, integration], scanned_row)?,
        None => statement.query_map(params![org], scanned_row)?,
    };
    let mut scanned = Vec::<Scanned>::new();
    for row in rows {
        scanned.push(row?);
    }
    drop(statement);
    let paused: BTreeSet<String> = {
        let mut statement = conn.prepare(
            "SELECT integration_id FROM channel_contact_sync
              WHERE org_id = ?1 AND paused = 1",
        )?;
        let rows = statement.query_map(params![org], |row| row.get::<_, String>(0))?;
        let mut collected = BTreeSet::new();
        for row in rows {
            collected.insert(row?);
        }
        collected
    };
    let mut merged: BTreeMap<(String, String), Candidate> = BTreeMap::new();
    let mut paused_seen: BTreeSet<String> = BTreeSet::new();
    for (integration_id, peer, client_name, first, last) in scanned {
        if paused.contains(&integration_id) {
            paused_seen.insert(integration_id);
            continue;
        }
        let key = (integration_id.clone(), peer.clone());
        match merged.get_mut(&key) {
            Some(candidate) => {
                candidate.first = candidate.first.min(first);
                if last >= candidate.last_for_name {
                    candidate.last_for_name = last;
                    if client_name
                        .as_deref()
                        .is_some_and(|name| !name.trim().is_empty())
                    {
                        candidate.name = client_name;
                    }
                }
                candidate.last = candidate.last.max(last);
            }
            None => {
                merged.insert(
                    key,
                    Candidate {
                        integration: integration_id,
                        peer,
                        name: client_name.filter(|name| !name.trim().is_empty()),
                        first,
                        last,
                        last_for_name: last,
                    },
                );
            }
        }
    }
    let mut candidates = Vec::new();
    for candidate in merged.into_values() {
        let Some(normalized) = normalize_key(&candidate.peer) else {
            continue;
        };
        if is_excluded_external_key(&normalized) {
            continue;
        }
        let (phone, _) = peer_identity(&candidate.peer);
        let line = line_phone(conn, org, &candidate.integration);
        if same_line_number(phone.as_deref(), line.as_deref()) {
            continue;
        }
        candidates.push(candidate);
    }
    Ok((candidates, paused_seen.len()))
}

fn channel_contact_exists(
    conn: &Connection,
    org: &str,
    candidate: &Candidate,
    phone: &Option<String>,
) -> TransitionOutcome<bool> {
    let canonical = phone
        .clone()
        .or_else(|| normalize_key(&candidate.peer))
        .unwrap_or_default();
    let peer = normalize_key(&candidate.peer).unwrap_or_default();
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM channel_contacts
          WHERE org_id = ?1 AND integration_id = ?2
            AND (external_key = ?3 OR external_key = ?4 OR phone = ?5 OR alias = ?4)",
        params![
            org,
            candidate.integration,
            canonical,
            peer,
            phone.as_deref().unwrap_or("")
        ],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}

fn org_would_change(
    conn: &Connection,
    org: &str,
    candidate: &Candidate,
    phone: &Option<String>,
) -> TransitionOutcome<bool> {
    let owner: Option<String> = conn.query_row(
        "SELECT owner_actor_id FROM integrations WHERE org_id = ?1 AND id = ?2",
        params![org, candidate.integration],
        |row| row.get(0),
    )?;
    if owner.is_some() {
        return Ok(false);
    }
    let canonical = phone
        .clone()
        .or_else(|| normalize_key(&candidate.peer))
        .unwrap_or_default();
    let origin: Option<(i64, i64)> = conn
        .query_row(
            "SELECT first_contact_at, last_contact_at FROM org_contact_origins
              WHERE org_id = ?1 AND integration_id = ?2 AND external_key = ?3",
            params![org, candidate.integration, canonical],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(StoreError::from)?;
    Ok(match origin {
        None => true,
        Some((first, last)) => first != candidate.first || last != candidate.last,
    })
}

fn backfill_in(
    conn: &Connection,
    org: OrgId,
    integration: Option<IntegrationId>,
    apply: bool,
) -> TransitionOutcome<BackfillReport> {
    let text_org = org.to_string();
    let text_integration = integration.map(|id| id.to_string());
    if let Some(integration) = text_integration.as_deref() {
        belongs(conn, "integrations", "integration", &text_org, integration)?;
    }
    let (candidates, paused_integrations) =
        scan_candidates(conn, &text_org, text_integration.as_deref())?;
    let mut report = BackfillReport {
        peers: candidates.len(),
        paused_integrations,
        ..BackfillReport::default()
    };
    for candidate in &candidates {
        let integration_id: IntegrationId = candidate
            .integration
            .parse()
            .map_err(|error| StoreError::Domain(error))?;
        let (phone, alias) = peer_identity(&candidate.peer);
        if apply {
            let line = line_phone(conn, &text_org, &candidate.integration);
            let steps: [(i64, Option<String>); 2] = if candidate.first == candidate.last {
                [
                    (candidate.first, candidate.name.clone()),
                    (candidate.first, None),
                ]
            } else {
                [
                    (candidate.first, None),
                    (candidate.last, candidate.name.clone()),
                ]
            };
            let step_count = if candidate.first == candidate.last {
                1
            } else {
                2
            };
            let mut org_changed = false;
            for (observed_at, profile_name) in steps.iter().take(step_count) {
                let outcome = record_inbound(
                    conn,
                    InboundContact {
                        org_id: org,
                        integration_id,
                        external_key: &candidate.peer,
                        phone: phone.as_deref(),
                        alias: alias.as_deref(),
                        profile_name: profile_name.as_deref(),
                        line_phone: line.as_deref(),
                        observed_at: *observed_at,
                    },
                )?;
                report.channel_created += outcome.created;
                org_changed = org_changed || outcome.org_changed;
            }
            if org_changed {
                report.org_changed += 1;
            }
        } else {
            if channel_contact_exists(conn, &text_org, candidate, &phone)? {
                report.channel_existing += 1;
            } else {
                report.channel_created += 1;
            }
            if org_would_change(conn, &text_org, candidate, &phone)? {
                report.org_changed += 1;
            }
        }
    }
    if apply {
        report.channel_existing = report.peers.saturating_sub(report.channel_created);
    }
    Ok(report)
}

fn count_where(
    conn: &Connection,
    sql: &str,
    params: &[rusqlite::types::Value],
) -> TransitionOutcome<usize> {
    let count: i64 = conn.query_row(sql, rusqlite::params_from_iter(params.iter()), |row| {
        row.get(0)
    })?;
    Ok(count.max(0) as usize)
}

fn text_value(value: &str) -> rusqlite::types::Value {
    rusqlite::types::Value::Text(value.to_owned())
}

fn purge_in(
    conn: &Connection,
    org: &str,
    selector: &ContactPurgeSelector,
    apply: bool,
    now: i64,
) -> TransitionOutcome<PurgeReport> {
    match selector {
        ContactPurgeSelector::Org => {
            let report = PurgeReport {
                channel_contacts: count_where(
                    conn,
                    "SELECT COUNT(*) FROM channel_contacts WHERE org_id = ?1",
                    &[text_value(org)],
                )?,
                org_contacts: count_where(
                    conn,
                    "SELECT COUNT(*) FROM org_contacts WHERE org_id = ?1",
                    &[text_value(org)],
                )?,
                org_origins: count_where(
                    conn,
                    "SELECT COUNT(*) FROM org_contact_origins WHERE org_id = ?1",
                    &[text_value(org)],
                )?,
                saved_names: count_where(
                    conn,
                    "SELECT COUNT(*) FROM channel_contacts
                      WHERE org_id = ?1 AND address_book_name IS NOT NULL
                        AND address_book_name <> ''",
                    &[text_value(org)],
                )?,
            };
            if apply {
                conn.execute(
                    "DELETE FROM org_contact_origins WHERE org_id = ?1",
                    params![org],
                )
                .map_err(|error| StoreError::from_write("org_contact_origins", error))?;
                conn.execute(
                    "DELETE FROM channel_contacts WHERE org_id = ?1",
                    params![org],
                )
                .map_err(|error| StoreError::from_write("channel_contacts", error))?;
                conn.execute("DELETE FROM org_contacts WHERE org_id = ?1", params![org])
                    .map_err(|error| StoreError::from_write("org_contacts", error))?;
            }
            Ok(report)
        }
        ContactPurgeSelector::Integration(integration) => {
            let text_integration = integration.to_string();
            let exists: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM integrations WHERE org_id = ?1 AND id = ?2",
                    params![org, text_integration],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            if exists.is_none() {
                return Err(integration_not_found(&text_integration));
            }
            let report = PurgeReport {
                channel_contacts: count_where(
                    conn,
                    "SELECT COUNT(*) FROM channel_contacts
                      WHERE org_id = ?1 AND integration_id = ?2",
                    &[text_value(org), text_value(&text_integration)],
                )?,
                org_contacts: 0,
                org_origins: count_where(
                    conn,
                    "SELECT COUNT(*) FROM org_contact_origins
                      WHERE org_id = ?1 AND integration_id = ?2",
                    &[text_value(org), text_value(&text_integration)],
                )?,
                saved_names: count_where(
                    conn,
                    "SELECT COUNT(*) FROM channel_contacts
                      WHERE org_id = ?1 AND integration_id = ?2
                        AND address_book_name IS NOT NULL AND address_book_name <> ''",
                    &[text_value(org), text_value(&text_integration)],
                )?,
            };
            if apply {
                let affected: Vec<String> = {
                    let mut statement = conn.prepare(
                        "SELECT DISTINCT org_contact_id FROM org_contact_origins
                          WHERE org_id = ?1 AND integration_id = ?2",
                    )?;
                    let rows = statement.query_map(params![org, text_integration], |row| {
                        row.get::<_, String>(0)
                    })?;
                    let mut collected = Vec::new();
                    for row in rows {
                        collected.push(row?);
                    }
                    collected
                };
                conn.execute(
                    "DELETE FROM channel_contacts
                      WHERE org_id = ?1 AND integration_id = ?2",
                    params![org, text_integration],
                )
                .map_err(|error| StoreError::from_write("channel_contacts", error))?;
                conn.execute(
                    "DELETE FROM org_contact_origins
                      WHERE org_id = ?1 AND integration_id = ?2",
                    params![org, text_integration],
                )
                .map_err(|error| StoreError::from_write("org_contact_origins", error))?;
                for contact_id in affected {
                    refresh_org_contact(conn, org, &contact_id, now)?;
                }
            }
            Ok(report)
        }
        ContactPurgeSelector::Contact(contact_id) => {
            belongs(conn, "org_contacts", "org contact", org, contact_id)?;
            let report = PurgeReport {
                channel_contacts: 0,
                org_contacts: 1,
                org_origins: count_where(
                    conn,
                    "SELECT COUNT(*) FROM org_contact_origins
                      WHERE org_id = ?1 AND org_contact_id = ?2",
                    &[text_value(org), text_value(contact_id)],
                )?,
                saved_names: 0,
            };
            if apply {
                conn.execute(
                    "DELETE FROM org_contact_origins
                      WHERE org_id = ?1 AND org_contact_id = ?2",
                    params![org, contact_id],
                )
                .map_err(|error| StoreError::from_write("org_contact_origins", error))?;
                conn.execute(
                    "DELETE FROM org_contacts WHERE org_id = ?1 AND id = ?2",
                    params![org, contact_id],
                )
                .map_err(|error| StoreError::from_write("org_contacts", error))?;
            }
            Ok(report)
        }
    }
}

impl ContactAdmin<'_> {
    pub fn backfill_preview(
        &self,
        org: OrgId,
        integration: Option<IntegrationId>,
    ) -> TransitionOutcome<BackfillReport> {
        self.0
            .read(move |conn| backfill_in(conn, org, integration, false))
    }

    pub fn backfill_apply(
        &self,
        org: OrgId,
        integration: Option<IntegrationId>,
    ) -> TransitionOutcome<BackfillReport> {
        self.0
            .write(move |conn| backfill_in(conn, org, integration, true))
    }

    pub fn purge_preview(
        &self,
        org: OrgId,
        selector: &ContactPurgeSelector,
    ) -> TransitionOutcome<PurgeReport> {
        let text_org = org.to_string();
        let selector = selector.clone();
        let now = self.0.now();
        self.0
            .read(move |conn| purge_in(conn, &text_org, &selector, false, now))
    }

    pub fn purge_apply(
        &self,
        org: OrgId,
        selector: &ContactPurgeSelector,
    ) -> TransitionOutcome<PurgeReport> {
        let text_org = org.to_string();
        let selector = selector.clone();
        let now = self.0.now();
        self.0
            .write(move |conn| purge_in(conn, &text_org, &selector, true, now))
    }
}
