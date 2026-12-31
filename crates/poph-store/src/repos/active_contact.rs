use std::collections::BTreeSet;

use poph_types::{
    AgentId, AuditId, ConversationId, DepartmentId, DomainError, IntegrationId, OrgId,
};
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde_json::json;

use crate::Store;
use crate::admin_integrations::channel_integration_in;
use crate::contact_names::{LIMIT_NAME, clean_text, format_phone, name_is_phone, normalize_phone};
use crate::error::{StoreError, TransitionOutcome};
use crate::model::ConversationStatus;
use crate::repos::actor_offboarding::require_active;
use crate::repos::agents::{RESERVED_AGENT_SLUGS, ensure_no_assistant_anchor};
use crate::repos::cases::create_case_for_conversation;
use crate::repos::column_id;
use crate::repos::contacts::{derive_label, ensure_active_contact, parse_configuration};
use crate::repos::conversations::{ReopenOutcome, ReopenSource, reopen_conversation_conn};
use crate::repos::org_events::{
    EVENT_ASSIGNMENT_CHANGED, EVENT_CONVERSATION_UPDATED, publish_conversation,
    write as write_org_event,
};

pub const REASON_NOT_COMPATIBLE: &str = "not_compatible";
pub const REASON_CHANNEL_DISCONNECTED: &str = "channel_disconnected";
pub const REASON_ASSISTANT_UNAVAILABLE: &str = "assistant_unavailable";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveContactTarget {
    Phone(String),
    Contact(String),
    ChannelContact(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveContactDestination {
    Personal,
    Department(DepartmentId),
}

impl ActiveContactDestination {
    pub fn as_text(&self) -> &'static str {
        match self {
            ActiveContactDestination::Personal => "personal",
            ActiveContactDestination::Department(_) => "department",
        }
    }

    pub fn department(&self) -> Option<DepartmentId> {
        match self {
            ActiveContactDestination::Personal => None,
            ActiveContactDestination::Department(id) => Some(*id),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveContactExistingChoice {
    Reopen,
    Separate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveContactScope {
    Company,
    Personal,
}

impl ActiveContactScope {
    pub fn as_text(self) -> &'static str {
        match self {
            ActiveContactScope::Company => "company",
            ActiveContactScope::Personal => "personal",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveContactSuggestion {
    Reopen,
    Create,
}

impl ActiveContactSuggestion {
    pub fn as_text(self) -> &'static str {
        match self {
            ActiveContactSuggestion::Reopen => "reopen",
            ActiveContactSuggestion::Create => "create",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveContactOutcome {
    Created,
    Reopened,
    TakenOver,
    Unchanged,
}

impl ActiveContactOutcome {
    pub fn as_text(self) -> &'static str {
        match self {
            ActiveContactOutcome::Created => "created",
            ActiveContactOutcome::Reopened => "reopened",
            ActiveContactOutcome::TakenOver => "taken_over",
            ActiveContactOutcome::Unchanged => "unchanged",
        }
    }

    pub fn is_created(self) -> bool {
        self == ActiveContactOutcome::Created
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveContactPreviewRequest {
    pub actor_id: String,
    pub target: ActiveContactTarget,
    pub integration_id: Option<IntegrationId>,
    pub destination: ActiveContactDestination,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveContactOpenRequest {
    pub actor_id: String,
    pub target: ActiveContactTarget,
    pub integration_id: IntegrationId,
    pub destination: ActiveContactDestination,
    pub existing: ActiveContactExistingChoice,
    pub expected_version: Option<u64>,
    pub with_assistant: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveContactContact {
    pub name: Option<String>,
    pub phone: Option<String>,
    pub avatar_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveContactChannel {
    pub integration_id: IntegrationId,
    pub label: String,
    pub personal_line: bool,
    pub selected: bool,
    pub kind: String,
    pub status: String,
    pub connection_state: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveContactDepartment {
    pub id: DepartmentId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveContactAttendant {
    pub kind: String,
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveContactExisting {
    pub conversation_id: ConversationId,
    pub scope: ActiveContactScope,
    pub version: u64,
    pub status: ConversationStatus,
    pub department: Option<ActiveContactDepartment>,
    pub attended_by: Option<ActiveContactAttendant>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveContactAssistant {
    pub agent_id: AgentId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveContactPreview {
    pub contact: ActiveContactContact,
    pub channels: Vec<ActiveContactChannel>,
    pub existing: Option<ActiveContactExisting>,
    pub assistant: Option<ActiveContactAssistant>,
    pub suggested: ActiveContactSuggestion,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveContactOpened {
    pub conversation_id: ConversationId,
    pub outcome: ActiveContactOutcome,
    pub personal: bool,
}

pub struct ActiveContact<'a>(pub(crate) &'a Store);

impl Store {
    pub fn active_contact(&self) -> ActiveContact<'_> {
        ActiveContact(self)
    }
}

impl ActiveContact<'_> {
    pub fn preview(
        &self,
        org: OrgId,
        request: ActiveContactPreviewRequest,
    ) -> TransitionOutcome<ActiveContactPreview> {
        let text_org = org.to_string();
        self.0
            .read(move |conn| preview_in(conn, &text_org, &request))
    }

    pub fn open(
        &self,
        org: OrgId,
        request: ActiveContactOpenRequest,
    ) -> TransitionOutcome<ActiveContactOpened> {
        let now = self.0.now();
        let text_org = org.to_string();
        self.0
            .write(move |conn| open_in(conn, &text_org, now, &request))
    }
}

struct ResolvedTarget {
    phone: Option<String>,
    peer: String,
    keys: Vec<String>,
}

struct CandidateChannel {
    integration_id: IntegrationId,
    integration_text: String,
    label: String,
    personal_line: bool,
    kind: String,
    status: String,
    connection_state: String,
    agent_id: String,
}

struct ExistingConversation {
    id: ConversationId,
    personal_owner_id: Option<String>,
    status: ConversationStatus,
    version: u64,
    target_department_id: Option<DepartmentId>,
    assignee_id: Option<String>,
    assigned_at: Option<i64>,
    agent_id: AgentId,
    agent_slug: Option<String>,
    agent_name: Option<String>,
    assistant_after_first_message: bool,
}

enum DesiredAgent {
    Fixed(String),
    Candidate(Option<String>),
}

fn invalid_phone() -> StoreError {
    StoreError::Domain(DomainError::Validation {
        field: "phone",
        reason: "provide 8 to 15 digits".to_owned(),
    })
}

fn active_conflict(id: &str, reason: &str) -> StoreError {
    StoreError::Domain(DomainError::Conflict {
        entity: "active_contact",
        id: id.to_owned(),
        reason: reason.to_owned(),
    })
}

fn phone_target(raw: &str) -> TransitionOutcome<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || !trimmed.chars().all(|character| {
            character.is_ascii_digit() || matches!(character, '+' | ' ' | '-' | '(' | ')' | '.')
        })
    {
        return Err(invalid_phone());
    }
    let digits: String = trimmed.chars().filter(char::is_ascii_digit).collect();
    if !(8..=15).contains(&digits.len()) {
        return Err(invalid_phone());
    }
    Ok(digits)
}

fn stored_phone(raw: &str) -> Option<String> {
    normalize_phone(raw)
}

fn push_key(keys: &mut BTreeSet<String>, value: Option<&str>) {
    if let Some(clean) = value.map(str::trim).filter(|text| !text.is_empty()) {
        keys.insert(clean.to_owned());
    }
}

fn resolve_target_conn(
    conn: &Connection,
    org: &str,
    target: &ActiveContactTarget,
) -> TransitionOutcome<ResolvedTarget> {
    match target {
        ActiveContactTarget::Phone(raw) => {
            let digits = phone_target(raw)?;
            let mut keys = BTreeSet::new();
            keys.insert(digits.clone());
            Ok(ResolvedTarget {
                phone: Some(digits.clone()),
                peer: digits,
                keys: keys.into_iter().collect(),
            })
        }
        ActiveContactTarget::Contact(id) => resolve_contact_target(conn, org, id),
        ActiveContactTarget::ChannelContact(id) => resolve_channel_contact_target(conn, org, id),
    }
}

fn resolve_contact_target(
    conn: &Connection,
    org: &str,
    id: &str,
) -> TransitionOutcome<ResolvedTarget> {
    let found: Option<Option<String>> = conn
        .query_row(
            "SELECT phone FROM org_contacts WHERE org_id = ?1 AND id = ?2",
            params![org, id],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    let Some(stored) = found else {
        return Err(DomainError::NotFound {
            entity: "contact",
            id: id.to_owned(),
        }
        .into());
    };
    let mut phone = stored.as_deref().and_then(stored_phone);
    let mut keys = BTreeSet::new();
    push_key(&mut keys, phone.as_deref());
    {
        let mut statement = conn.prepare(
            "SELECT o.external_key, cc.phone, cc.alias
               FROM org_contact_origins o
               LEFT JOIN channel_contacts cc
                 ON cc.org_id = o.org_id
                AND cc.integration_id = o.integration_id
                AND cc.external_key = o.external_key
              WHERE o.org_id = ?1 AND o.org_contact_id = ?2
              ORDER BY o.last_contact_at DESC, o.id",
        )?;
        let rows = statement.query_map(params![org, id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?;
        let mut collected = Vec::new();
        for row in rows {
            collected.push(row?);
        }
        for (external_key, channel_phone, alias) in collected {
            if phone.is_none() {
                phone = channel_phone.as_deref().and_then(stored_phone);
                if phone.is_none() && external_key.chars().all(|c| c.is_ascii_digit()) {
                    phone = stored_phone(&external_key);
                }
            }
            push_key(
                &mut keys,
                channel_phone.as_deref().and_then(stored_phone).as_deref(),
            );
            push_key(&mut keys, Some(&external_key));
            push_key(&mut keys, alias.as_deref());
        }
    }
    let peer = phone
        .clone()
        .or_else(|| keys.iter().next().cloned())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            StoreError::Domain(DomainError::Validation {
                field: "target",
                reason: "the contact has no reachable identifier".to_owned(),
            })
        })?;
    push_key(&mut keys, Some(&peer));
    Ok(ResolvedTarget {
        phone,
        peer,
        keys: keys.into_iter().collect(),
    })
}

fn resolve_channel_contact_target(
    conn: &Connection,
    org: &str,
    id: &str,
) -> TransitionOutcome<ResolvedTarget> {
    let found: Option<(Option<String>, String, Option<String>)> = conn
        .query_row(
            "SELECT phone, external_key, alias
               FROM channel_contacts
              WHERE org_id = ?1 AND id = ?2",
            params![org, id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(StoreError::from)?;
    let Some((stored, external_key, alias)) = found else {
        return Err(DomainError::NotFound {
            entity: "channel_contact",
            id: id.to_owned(),
        }
        .into());
    };
    let mut phone = stored.as_deref().and_then(stored_phone);
    if phone.is_none() && external_key.chars().all(|c| c.is_ascii_digit()) {
        phone = stored_phone(&external_key);
    }
    let peer = phone
        .clone()
        .unwrap_or_else(|| external_key.trim().to_owned());
    if peer.is_empty() {
        return Err(DomainError::Validation {
            field: "target",
            reason: "the channel contact has no reachable identifier".to_owned(),
        }
        .into());
    }
    let mut keys = BTreeSet::new();
    push_key(&mut keys, phone.as_deref());
    push_key(&mut keys, Some(&external_key));
    push_key(&mut keys, alias.as_deref());
    push_key(&mut keys, Some(&peer));
    Ok(ResolvedTarget {
        phone,
        peer,
        keys: keys.into_iter().collect(),
    })
}

fn org_contact_avatar(
    conn: &Connection,
    org: &str,
    actor: &str,
    contact_id: &str,
) -> TransitionOutcome<Option<String>> {
    conn.query_row(
        "SELECT a.version FROM contact_avatars a
           JOIN org_contact_origins o
             ON o.org_id = a.org_id
            AND o.integration_id = a.integration_id
            AND o.external_key = a.identity_key
          WHERE o.org_id = ?1 AND o.org_contact_id = ?2
            AND a.kind = 'contact' AND a.state = 'ready'
            AND EXISTS (
                SELECT 1 FROM integrations i
                 WHERE i.org_id = o.org_id AND i.id = o.integration_id
                   AND (i.owner_actor_id IS NULL OR i.owner_actor_id = ?3)
            )
          ORDER BY o.last_contact_at DESC, a.version
          LIMIT 1",
        params![org, contact_id, actor],
        |row| row.get(0),
    )
    .optional()
    .map_err(StoreError::from)
}

fn channel_contact_avatar(
    conn: &Connection,
    org: &str,
    integration: &str,
    external_key: &str,
) -> TransitionOutcome<Option<String>> {
    conn.query_row(
        "SELECT version FROM contact_avatars
          WHERE org_id = ?1 AND integration_id = ?2 AND kind = 'contact'
            AND identity_key = ?3 AND state = 'ready'",
        params![org, integration, external_key],
        |row| row.get(0),
    )
    .optional()
    .map_err(StoreError::from)
}

fn preview_contact_conn(
    conn: &Connection,
    org: &str,
    actor: &str,
    target: &ActiveContactTarget,
    resolved: &ResolvedTarget,
) -> TransitionOutcome<ActiveContactContact> {
    let mut phone_display = resolved.phone.as_deref().map(format_phone);
    let mut name: Option<String> = None;
    let mut avatar: Option<String> = None;
    let mut external_key = resolved.peer.clone();
    match target {
        ActiveContactTarget::Contact(id) => {
            if let Some((stored_name, stored_phone_raw)) = conn
                .query_row(
                    "SELECT name, phone FROM org_contacts WHERE org_id = ?1 AND id = ?2",
                    params![org, id],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
                )
                .optional()
                .map_err(StoreError::from)?
            {
                name = Some(stored_name);
                if phone_display.is_none()
                    && let Some(digits) = stored_phone_raw.as_deref().and_then(stored_phone)
                {
                    phone_display = Some(format_phone(&digits));
                }
                avatar = org_contact_avatar(conn, org, actor, id)?;
            }
        }
        ActiveContactTarget::ChannelContact(id) => {
            if let Some((display_name, key, integration_raw)) = conn
                .query_row(
                    "SELECT display_name, external_key, integration_id
                       FROM channel_contacts
                      WHERE org_id = ?1 AND id = ?2",
                    params![org, id],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                        ))
                    },
                )
                .optional()
                .map_err(StoreError::from)?
            {
                name = Some(display_name);
                external_key = key.clone();
                avatar = channel_contact_avatar(conn, org, &integration_raw, &key)?;
            }
        }
        ActiveContactTarget::Phone(_) => {
            if let Some(digits) = resolved.phone.as_deref() {
                let identity = format!("phone:{digits}");
                if let Some((id, stored_name)) = conn
                    .query_row(
                        "SELECT id, name FROM org_contacts
                          WHERE org_id = ?1 AND identity = ?2",
                        params![org, identity],
                        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                    )
                    .optional()
                    .map_err(StoreError::from)?
                {
                    name = Some(stored_name);
                    avatar = org_contact_avatar(conn, org, actor, &id)?;
                } else if let Some((display_name, integration_raw, key)) = conn
                    .query_row(
                        "SELECT cc.display_name, cc.integration_id, cc.external_key
                           FROM channel_contacts cc
                           JOIN integrations i
                             ON i.org_id = cc.org_id AND i.id = cc.integration_id
                          WHERE cc.org_id = ?1 AND cc.phone = ?2
                            AND (i.owner_actor_id IS NULL OR i.owner_actor_id = ?3)
                          ORDER BY cc.last_seen_at DESC, cc.id
                          LIMIT 1",
                        params![org, digits, actor],
                        |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                row.get::<_, String>(1)?,
                                row.get::<_, String>(2)?,
                            ))
                        },
                    )
                    .optional()
                    .map_err(StoreError::from)?
                {
                    name = Some(display_name);
                    external_key = key.clone();
                    avatar = channel_contact_avatar(conn, org, &integration_raw, &key)?;
                }
            }
        }
    }
    let display_name = name.and_then(|raw| {
        let clean = clean_text(&raw, LIMIT_NAME)?;
        let phone_key = resolved.phone.as_deref();
        if name_is_phone(&clean, phone_key, &external_key)
            || name_is_phone(&clean, phone_key, &resolved.peer)
        {
            None
        } else {
            Some(clean)
        }
    });
    Ok(ActiveContactContact {
        name: display_name,
        phone: phone_display,
        avatar_version: avatar,
    })
}

fn candidate_channels_conn(
    conn: &Connection,
    org: &str,
    actor: &str,
    destination: &ActiveContactDestination,
) -> TransitionOutcome<Vec<CandidateChannel>> {
    let mut statement = conn.prepare(
        "SELECT i.id, i.kind, i.status, i.connection_state, i.config_json, i.owner_actor_id,
                i.agent_id
           FROM integrations i
           JOIN agents a ON a.org_id = i.org_id AND a.id = i.agent_id
          WHERE i.org_id = ?1
            AND lower(trim(i.kind)) = 'whatsapp'
            AND i.status = 'active'
            AND i.connection_state = 'connected'
            AND (i.owner_actor_id IS NULL OR i.owner_actor_id = ?2)
          ORDER BY i.id",
    )?;
    let rows = statement.query_map(params![org, actor], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, Option<String>>(5)?,
            row.get::<_, String>(6)?,
        ))
    })?;
    let mut raw = Vec::new();
    for row in rows {
        raw.push(row?);
    }
    let mut channels = Vec::new();
    for (id, kind, status, connection_state, config_json, owner, agent_id) in raw {
        let personal_line = owner.is_some();
        if matches!(destination, ActiveContactDestination::Department(_)) && personal_line {
            continue;
        }
        let integration_id: IntegrationId = id.parse().map_err(|_| {
            StoreError::Internal(format!("malformed integration id `{id}` on integration"))
        })?;
        let configuration = parse_configuration(&config_json);
        let label = derive_label(&configuration, &kind);
        channels.push(CandidateChannel {
            integration_id,
            integration_text: id,
            label,
            personal_line,
            kind,
            status,
            connection_state,
            agent_id,
        });
    }
    Ok(channels)
}

fn company_conversation_on_lines(
    conn: &Connection,
    org: &str,
    integrations: &[String],
    keys: &[String],
) -> TransitionOutcome<Option<String>> {
    if integrations.is_empty() || keys.is_empty() {
        return Ok(None);
    }
    let mut values: Vec<SqlValue> = vec![SqlValue::Text(org.to_owned())];
    let integration_marks: Vec<String> = integrations
        .iter()
        .map(|id| {
            values.push(SqlValue::Text(id.clone()));
            format!("?{}", values.len())
        })
        .collect();
    let key_marks: Vec<String> = keys
        .iter()
        .map(|key| {
            values.push(SqlValue::Text(key.clone()));
            format!("?{}", values.len())
        })
        .collect();
    let sql = format!(
        "SELECT c.integration_id FROM conversations c
          WHERE c.org_id = ?1
            AND c.integration_id IN ({})
            AND c.external_peer IN ({})
            AND c.channel <> 'internal'
            AND c.personal_owner_id IS NULL
          ORDER BY CASE WHEN c.status IN ('open', 'transferred') THEN 0 ELSE 1 END,
                   c.updated_at DESC, c.id DESC
          LIMIT 1",
        integration_marks.join(", "),
        key_marks.join(", ")
    );
    conn.query_row(&sql, params_from_iter(values.iter()), |row| row.get(0))
        .optional()
        .map_err(StoreError::from)
}

fn personal_conversation_on_lines(
    conn: &Connection,
    org: &str,
    owner: &str,
    integrations: &[String],
    keys: &[String],
) -> TransitionOutcome<Option<String>> {
    if integrations.is_empty() || keys.is_empty() {
        return Ok(None);
    }
    let mut values: Vec<SqlValue> = vec![
        SqlValue::Text(org.to_owned()),
        SqlValue::Text(owner.to_owned()),
    ];
    let integration_marks: Vec<String> = integrations
        .iter()
        .map(|id| {
            values.push(SqlValue::Text(id.clone()));
            format!("?{}", values.len())
        })
        .collect();
    let key_marks: Vec<String> = keys
        .iter()
        .map(|key| {
            values.push(SqlValue::Text(key.clone()));
            format!("?{}", values.len())
        })
        .collect();
    let sql = format!(
        "SELECT c.integration_id FROM conversations c
          WHERE c.org_id = ?1
            AND c.personal_owner_id = ?2
            AND c.integration_id IN ({})
            AND c.external_peer IN ({})
            AND c.channel <> 'internal'
          ORDER BY CASE WHEN c.status IN ('open', 'transferred') THEN 0 ELSE 1 END,
                   c.updated_at DESC, c.id DESC
          LIMIT 1",
        integration_marks.join(", "),
        key_marks.join(", ")
    );
    conn.query_row(&sql, params_from_iter(values.iter()), |row| row.get(0))
        .optional()
        .map_err(StoreError::from)
}

fn select_channel_conn(
    conn: &Connection,
    org: &str,
    actor: &str,
    destination: &ActiveContactDestination,
    requested: Option<IntegrationId>,
    keys: &[String],
    channels: &[CandidateChannel],
) -> TransitionOutcome<Option<usize>> {
    if let Some(requested) = requested {
        return Ok(channels
            .iter()
            .position(|channel| channel.integration_id == requested));
    }
    let company_ids: Vec<String> = channels
        .iter()
        .filter(|channel| !channel.personal_line)
        .map(|channel| channel.integration_text.clone())
        .collect();
    if let Some(found) = company_conversation_on_lines(conn, org, &company_ids, keys)?
        && let Some(index) = channels
            .iter()
            .position(|channel| !channel.personal_line && channel.integration_text == found)
    {
        return Ok(Some(index));
    }
    if matches!(destination, ActiveContactDestination::Personal) {
        let personal_ids: Vec<String> = channels
            .iter()
            .filter(|channel| channel.personal_line)
            .map(|channel| channel.integration_text.clone())
            .collect();
        if let Some(found) = personal_conversation_on_lines(conn, org, actor, &personal_ids, keys)?
            && let Some(index) = channels
                .iter()
                .position(|channel| channel.personal_line && channel.integration_text == found)
        {
            return Ok(Some(index));
        }
        if let Some(index) = channels.iter().position(|channel| channel.personal_line) {
            return Ok(Some(index));
        }
    }
    if company_ids.len() == 1 {
        return Ok(channels.iter().position(|channel| !channel.personal_line));
    }
    Ok(None)
}

fn find_conversation_conn(
    conn: &Connection,
    org: &str,
    integration: &str,
    keys: &[String],
    personal_owner: Option<&str>,
) -> TransitionOutcome<Option<ExistingConversation>> {
    if keys.is_empty() {
        return Ok(None);
    }
    let mut values: Vec<SqlValue> = vec![
        SqlValue::Text(org.to_owned()),
        SqlValue::Text(integration.to_owned()),
        personal_owner
            .map(|owner| SqlValue::Text(owner.to_owned()))
            .unwrap_or(SqlValue::Null),
    ];
    let placeholders: Vec<String> = keys
        .iter()
        .map(|key| {
            values.push(SqlValue::Text(key.clone()));
            format!("?{}", values.len())
        })
        .collect();
    let sql = format!(
        "SELECT c.id, c.personal_owner_id, c.status, c.version, c.target_department_id,
                c.assignee_id, c.assigned_at, c.agent_id, a.slug, a.name,
                c.assistant_after_first_message
           FROM conversations c
           LEFT JOIN agents a ON a.org_id = c.org_id AND a.id = c.agent_id
          WHERE c.org_id = ?1
            AND c.integration_id = ?2
            AND c.personal_owner_id IS ?3
            AND c.external_peer IN ({})
            AND c.channel <> 'internal'
          ORDER BY CASE WHEN c.status IN ('open', 'transferred') THEN 0 ELSE 1 END,
                   c.updated_at DESC, c.id DESC
          LIMIT 1",
        placeholders.join(", ")
    );
    let row: Option<ExistingConversation> = conn
        .query_row(&sql, params_from_iter(values.iter()), |row| {
            let status_text: String = row.get(2)?;
            let status = ConversationStatus::from_text(&status_text).map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    2,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })?;
            let version: i64 = row.get(3)?;
            let department_raw: Option<String> = row.get(4)?;
            let department = department_raw.and_then(|raw| raw.parse::<DepartmentId>().ok());
            let flag: i64 = row.get(10)?;
            Ok(ExistingConversation {
                id: column_id::<ConversationId>(row, 0)?,
                personal_owner_id: row.get(1)?,
                status,
                version: u64::try_from(version).unwrap_or(0),
                target_department_id: department,
                assignee_id: row.get(5)?,
                assigned_at: row.get(6)?,
                agent_id: column_id::<AgentId>(row, 7)?,
                agent_slug: row.get(8)?,
                agent_name: row.get(9)?,
                assistant_after_first_message: flag != 0,
            })
        })
        .optional()
        .map_err(StoreError::from)?;
    Ok(row)
}

fn department_row(
    conn: &Connection,
    org: &str,
    department: DepartmentId,
) -> TransitionOutcome<Option<(String, String)>> {
    conn.query_row(
        "SELECT name, status FROM departments WHERE org_id = ?1 AND id = ?2",
        params![org, department.to_string()],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
    .map_err(StoreError::from)
}

fn department_name(
    conn: &Connection,
    org: &str,
    department: DepartmentId,
) -> TransitionOutcome<Option<String>> {
    conn.query_row(
        "SELECT name FROM departments WHERE org_id = ?1 AND id = ?2",
        params![org, department.to_string()],
        |row| row.get(0),
    )
    .optional()
    .map_err(StoreError::from)
}

fn department_assistant(
    conn: &Connection,
    org: &str,
    department: DepartmentId,
    preferred_agent: Option<&str>,
) -> TransitionOutcome<Option<ActiveContactAssistant>> {
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT a.id, a.name FROM agents a
              WHERE a.org_id = ?1
                AND a.kind = 'customer'
                AND a.status = 'active'
                AND a.slug NOT IN (?4, ?5)
                AND a.default_department_id = ?2
              ORDER BY CASE WHEN a.id = ?3 THEN 0 ELSE 1 END, a.name, a.id
              LIMIT 1",
            params![
                org,
                department.to_string(),
                preferred_agent,
                RESERVED_AGENT_SLUGS[0],
                RESERVED_AGENT_SLUGS[1]
            ],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(StoreError::from)?;
    let Some((id, name)) = row else {
        return Ok(None);
    };
    let agent_id: AgentId = id.parse().map_err(|_| {
        StoreError::Internal(format!("malformed assistant id `{id}` on department"))
    })?;
    Ok(Some(ActiveContactAssistant { agent_id, name }))
}

fn attendant_conn(
    conn: &Connection,
    org: &str,
    found: &ExistingConversation,
) -> TransitionOutcome<Option<ActiveContactAttendant>> {
    if let Some(actor_id) = found
        .personal_owner_id
        .clone()
        .or_else(|| found.assignee_id.clone())
    {
        let name: Option<String> = conn
            .query_row(
                "SELECT display_name FROM actor_profiles
                  WHERE org_id = ?1 AND actor_id = ?2",
                params![org, actor_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(StoreError::from)?;
        return Ok(Some(ActiveContactAttendant {
            kind: "human".to_owned(),
            name,
        }));
    }
    if found.status == ConversationStatus::Open
        && !found
            .agent_slug
            .as_deref()
            .is_some_and(|slug| RESERVED_AGENT_SLUGS.contains(&slug))
        && let Some(name) = found.agent_name.clone()
    {
        return Ok(Some(ActiveContactAttendant {
            kind: "agent".to_owned(),
            name: Some(name),
        }));
    }
    Ok(None)
}

fn existing_preview_conn(
    conn: &Connection,
    org: &str,
    actor: &str,
    destination: &ActiveContactDestination,
    channel: &CandidateChannel,
    keys: &[String],
) -> TransitionOutcome<Option<ActiveContactExisting>> {
    let found = match destination {
        ActiveContactDestination::Department(_) => {
            find_conversation_conn(conn, org, &channel.integration_text, keys, None)?
        }
        ActiveContactDestination::Personal => {
            if channel.personal_line {
                find_conversation_conn(conn, org, &channel.integration_text, keys, Some(actor))?
            } else {
                match find_conversation_conn(conn, org, &channel.integration_text, keys, None)? {
                    Some(company) => Some(company),
                    None => find_conversation_conn(
                        conn,
                        org,
                        &channel.integration_text,
                        keys,
                        Some(actor),
                    )?,
                }
            }
        }
    };
    let Some(found) = found else {
        return Ok(None);
    };
    let department = match found.target_department_id {
        Some(id) => {
            department_name(conn, org, id)?.map(|name| ActiveContactDepartment { id, name })
        }
        None => None,
    };
    let attended_by = attendant_conn(conn, org, &found)?;
    Ok(Some(ActiveContactExisting {
        conversation_id: found.id,
        scope: if found.personal_owner_id.is_some() {
            ActiveContactScope::Personal
        } else {
            ActiveContactScope::Company
        },
        version: found.version,
        status: found.status,
        department,
        attended_by,
    }))
}

fn preview_in(
    conn: &Connection,
    org: &str,
    request: &ActiveContactPreviewRequest,
) -> TransitionOutcome<ActiveContactPreview> {
    if let Some(requested) = request.integration_id {
        let exists: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM integrations WHERE org_id = ?1 AND id = ?2)",
                params![org, requested.to_string()],
                |row| row.get(0),
            )
            .map_err(StoreError::from)?;
        if !exists {
            return Err(DomainError::NotFound {
                entity: "integration",
                id: requested.to_string(),
            }
            .into());
        }
    }
    let resolved = resolve_target_conn(conn, org, &request.target)?;
    let contact = preview_contact_conn(conn, org, &request.actor_id, &request.target, &resolved)?;
    let channels = candidate_channels_conn(conn, org, &request.actor_id, &request.destination)?;
    let selected = select_channel_conn(
        conn,
        org,
        &request.actor_id,
        &request.destination,
        request.integration_id,
        &resolved.keys,
        &channels,
    )?;
    let assistant = match &request.destination {
        ActiveContactDestination::Department(department) => {
            let Some((_, status)) = department_row(conn, org, *department)? else {
                return Err(DomainError::NotFound {
                    entity: "department",
                    id: department.to_string(),
                }
                .into());
            };
            if status == "active" {
                let preferred = selected.map(|index| channels[index].agent_id.clone());
                department_assistant(conn, org, *department, preferred.as_deref())?
            } else {
                None
            }
        }
        ActiveContactDestination::Personal => None,
    };
    let existing = match selected {
        Some(index) => existing_preview_conn(
            conn,
            org,
            &request.actor_id,
            &request.destination,
            &channels[index],
            &resolved.keys,
        )?,
        None => None,
    };
    let suggested = if existing.is_some() {
        ActiveContactSuggestion::Reopen
    } else {
        ActiveContactSuggestion::Create
    };
    let channels_out = channels
        .into_iter()
        .enumerate()
        .map(|(index, channel)| ActiveContactChannel {
            integration_id: channel.integration_id,
            label: channel.label,
            personal_line: channel.personal_line,
            selected: selected == Some(index),
            kind: channel.kind,
            status: channel.status,
            connection_state: channel.connection_state,
        })
        .collect();
    Ok(ActiveContactPreview {
        contact,
        channels: channels_out,
        existing,
        assistant,
        suggested,
    })
}

fn existing_anchor_id(conn: &Connection, org: &str) -> TransitionOutcome<Option<String>> {
    conn.query_row(
        "SELECT id FROM agents WHERE org_id = ?1 AND slug = ?2",
        params![org, RESERVED_AGENT_SLUGS[1]],
        |row| row.get(0),
    )
    .optional()
    .map_err(StoreError::from)
}

#[allow(clippy::too_many_arguments)]
fn select_open_target(
    conn: &Connection,
    org: &str,
    actor: &str,
    integration: &str,
    personal_line: bool,
    destination: &ActiveContactDestination,
    existing: ActiveContactExistingChoice,
    keys: &[String],
) -> TransitionOutcome<Option<ExistingConversation>> {
    match destination {
        ActiveContactDestination::Department(_) => {
            find_conversation_conn(conn, org, integration, keys, None)
        }
        ActiveContactDestination::Personal => match existing {
            ActiveContactExistingChoice::Separate => {
                find_conversation_conn(conn, org, integration, keys, Some(actor))
            }
            ActiveContactExistingChoice::Reopen => {
                if personal_line {
                    find_conversation_conn(conn, org, integration, keys, Some(actor))
                } else {
                    match find_conversation_conn(conn, org, integration, keys, None)? {
                        Some(company) => Ok(Some(company)),
                        None => find_conversation_conn(conn, org, integration, keys, Some(actor)),
                    }
                }
            }
        },
    }
}

fn masked_phone(phone: Option<&str>) -> String {
    match phone {
        Some(digits) if digits.len() > 4 => format!("****{}", &digits[digits.len() - 4..]),
        _ => "****".to_owned(),
    }
}

fn audit_detail(
    outcome: ActiveContactOutcome,
    destination: &ActiveContactDestination,
    department: Option<&DepartmentId>,
    personal: bool,
    phone: Option<&str>,
) -> String {
    json!({
        "outcome": outcome.as_text(),
        "destination": destination.as_text(),
        "department_id": department.map(ToString::to_string),
        "personal": personal,
        "phone_masked": masked_phone(phone),
    })
    .to_string()
}

fn write_active_contact_audit(
    conn: &Connection,
    org: &str,
    actor: &str,
    conversation: &str,
    detail: &str,
    now: i64,
) -> TransitionOutcome<()> {
    conn.execute(
        "INSERT INTO audit_log
            (id, org_id, actor_kind, actor_id, action, entity, entity_id, detail_json, created_at)
         VALUES (?1, ?2, 'human', ?3, 'active_contact', 'conversation', ?4, ?5, ?6)",
        params![
            AuditId::generate().to_string(),
            org,
            actor,
            conversation,
            detail,
            now
        ],
    )
    .map_err(StoreError::from)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn publish_assignment(
    conn: &Connection,
    org: &str,
    conversation: &str,
    actor: &str,
    assigned_at: Option<i64>,
    department: Option<&DepartmentId>,
    previous_assignee: Option<&str>,
    previous_department: Option<&DepartmentId>,
    now: i64,
) -> TransitionOutcome<()> {
    let detail = json!({
        "conversation_id": conversation,
        "status": "transferred",
        "assignee_id": actor,
        "assigned_at": assigned_at,
        "actor_id": actor,
        "previous_assignee_id": previous_assignee,
        "target_department_id": department.map(ToString::to_string),
        "previous_target_department_id": previous_department.map(ToString::to_string),
    })
    .to_string();
    write_org_event(
        conn,
        org,
        Some(conversation),
        EVENT_CONVERSATION_UPDATED,
        &detail,
        now,
    )?;
    write_org_event(
        conn,
        org,
        Some(conversation),
        EVENT_ASSIGNMENT_CHANGED,
        &detail,
        now,
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn create_active_conversation(
    conn: &Connection,
    org: &str,
    actor: &str,
    integration: &ChannelContext<'_>,
    peer: &str,
    department: Option<DepartmentId>,
    agent_id: &str,
    personal_owner: Option<&str>,
    with_assistant: bool,
    now: i64,
) -> TransitionOutcome<ConversationId> {
    let id = ConversationId::generate();
    let text_id = id.to_string();
    conn.execute(
        "INSERT INTO conversations
            (id, org_id, agent_id, integration_id, channel, external_peer, status,
             target_department_id, summary, version, created_at, updated_at,
             last_message_at, assignee_id, assigned_at, personal_owner_id,
             assistant_after_first_message)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'transferred', ?7, NULL, 1, ?8, ?8, NULL, ?9, ?8, ?10, ?11)",
        params![
            &text_id,
            org,
            agent_id,
            integration.id,
            integration.kind,
            peer,
            department.map(|value| value.to_string()),
            now,
            actor,
            personal_owner,
            if with_assistant { 1 } else { 0 },
        ],
    )
    .map_err(StoreError::from)?;
    create_case_for_conversation(
        conn,
        org,
        &text_id,
        agent_id,
        integration.kind,
        Some(peer),
        now,
    )?;
    Ok(id)
}

struct ChannelContext<'a> {
    id: &'a str,
    kind: &'a str,
}

#[allow(clippy::too_many_arguments)]
fn update_active_conversation(
    conn: &Connection,
    org: &str,
    existing: &ExistingConversation,
    actor: &str,
    assigned_at: Option<i64>,
    department: Option<DepartmentId>,
    agent_id: &str,
    with_assistant: bool,
    now: i64,
) -> TransitionOutcome<()> {
    let id = existing.id.to_string();
    let changed = conn
        .execute(
            "UPDATE conversations
                SET status = 'transferred',
                    assignee_id = ?3,
                    assigned_at = ?4,
                    target_department_id = ?5,
                    agent_id = ?6,
                    assistant_after_first_message = ?7,
                    version = version + 1,
                    updated_at = ?8
              WHERE org_id = ?1 AND id = ?2 AND version = ?9",
            params![
                org,
                id,
                actor,
                assigned_at,
                department.map(|value| value.to_string()),
                agent_id,
                if with_assistant { 1 } else { 0 },
                now,
                existing.version as i64,
            ],
        )
        .map_err(StoreError::from)?;
    if changed == 0 {
        let current: Option<i64> = conn
            .query_row(
                "SELECT version FROM conversations WHERE org_id = ?1 AND id = ?2",
                params![org, id],
                |row| row.get(0),
            )
            .optional()
            .map_err(StoreError::from)?
            .flatten();
        return Err(DomainError::VersionConflict {
            entity: "conversation",
            id,
            expected: existing.version,
            current: current.map(|value| value.max(0) as u64).unwrap_or(0),
        }
        .into());
    }
    Ok(())
}

fn open_in(
    conn: &Connection,
    org: &str,
    now: i64,
    request: &ActiveContactOpenRequest,
) -> TransitionOutcome<ActiveContactOpened> {
    let actor = request.actor_id.clone();
    require_active(conn, org, &actor)?;
    let resolved = resolve_target_conn(conn, org, &request.target)?;
    let integration_text = request.integration_id.to_string();
    let Some(channel) =
        channel_integration_in(conn, org, &integration_text, request.integration_id)?
    else {
        return Err(DomainError::NotFound {
            entity: "integration",
            id: integration_text,
        }
        .into());
    };
    if !channel.kind.eq_ignore_ascii_case("whatsapp") {
        return Err(active_conflict(&integration_text, REASON_NOT_COMPATIBLE));
    }
    if let Some(owner) = channel.owner_actor_id.as_deref() {
        if owner != actor {
            return Err(DomainError::NotFound {
                entity: "integration",
                id: integration_text,
            }
            .into());
        }
        if matches!(request.destination, ActiveContactDestination::Department(_)) {
            return Err(active_conflict(&integration_text, REASON_NOT_COMPATIBLE));
        }
    }
    let connection_state: Option<String> = conn
        .query_row(
            "SELECT connection_state FROM integrations WHERE org_id = ?1 AND id = ?2",
            params![org, integration_text],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    if channel.status != "active" || connection_state.as_deref() != Some("connected") {
        return Err(active_conflict(
            &integration_text,
            REASON_CHANNEL_DISCONNECTED,
        ));
    }
    if matches!(request.destination, ActiveContactDestination::Department(_))
        && request.existing == ActiveContactExistingChoice::Separate
    {
        return Err(StoreError::Domain(DomainError::Validation {
            field: "existing",
            reason: "`separate` only applies to a personal destination".to_owned(),
        }));
    }
    let personal_line = channel.owner_actor_id.is_some();
    let preferred_agent = channel.agent_id.to_string();
    let (department_choice, assistant, requested_assistant) = match &request.destination {
        ActiveContactDestination::Department(department) => {
            let Some((_, status)) = department_row(conn, org, *department)? else {
                return Err(DomainError::NotFound {
                    entity: "department",
                    id: department.to_string(),
                }
                .into());
            };
            if status != "active" {
                return Err(StoreError::Domain(DomainError::Conflict {
                    entity: "department",
                    id: department.to_string(),
                    reason: "the department is not active".to_owned(),
                }));
            }
            let assistant =
                department_assistant(conn, org, *department, Some(preferred_agent.as_str()))?;
            if request.with_assistant && assistant.is_none() {
                return Err(active_conflict(
                    &department.to_string(),
                    REASON_ASSISTANT_UNAVAILABLE,
                ));
            }
            let flag = request.with_assistant && assistant.is_some();
            (Some(*department), assistant, flag)
        }
        ActiveContactDestination::Personal => (None, None, false),
    };
    let anchor_existing = existing_anchor_id(conn, org)?;
    let department_agent = assistant
        .as_ref()
        .map(|value| value.agent_id.to_string())
        .or_else(|| anchor_existing.clone());
    let existing = select_open_target(
        conn,
        org,
        &actor,
        &integration_text,
        personal_line,
        &request.destination,
        request.existing,
        &resolved.keys,
    )?;
    let channel_context = ChannelContext {
        id: &integration_text,
        kind: &channel.kind,
    };
    let Some(existing) = existing else {
        let personal = matches!(request.destination, ActiveContactDestination::Personal);
        let agent_id = match department_agent {
            Some(id) => id,
            None => ensure_no_assistant_anchor(conn, org, now)?,
        };
        let flag = if personal { false } else { requested_assistant };
        ensure_active_contact(
            conn,
            org,
            &integration_text,
            &resolved.peer,
            resolved.phone.as_deref(),
            now,
        )?;
        let conversation_id = create_active_conversation(
            conn,
            org,
            &actor,
            &channel_context,
            &resolved.peer,
            department_choice,
            &agent_id,
            personal.then_some(actor.as_str()),
            flag,
            now,
        )?;
        let text_id = conversation_id.to_string();
        let detail = json!({
            "conversation_id": &text_id,
            "status": "transferred",
            "assignee_id": &actor,
            "target_department_id": department_choice.map(|value| value.to_string()),
        })
        .to_string();
        write_org_event(
            conn,
            org,
            Some(&text_id),
            EVENT_CONVERSATION_UPDATED,
            &detail,
            now,
        )?;
        publish_assignment(
            conn,
            org,
            &text_id,
            &actor,
            Some(now),
            department_choice.as_ref(),
            None,
            None,
            now,
        )?;
        let detail = audit_detail(
            ActiveContactOutcome::Created,
            &request.destination,
            department_choice.as_ref(),
            personal,
            resolved.phone.as_deref(),
        );
        write_active_contact_audit(conn, org, &actor, &text_id, &detail, now)?;
        return Ok(ActiveContactOpened {
            conversation_id,
            outcome: ActiveContactOutcome::Created,
            personal,
        });
    };
    let (desired_owner, desired_department, desired_agent, desired_flag, desired_personal) =
        match &request.destination {
            ActiveContactDestination::Department(_) => (
                None,
                department_choice,
                DesiredAgent::Candidate(department_agent),
                requested_assistant,
                false,
            ),
            ActiveContactDestination::Personal => {
                if existing.personal_owner_id.is_some() {
                    (
                        Some(actor.clone()),
                        None,
                        DesiredAgent::Fixed(existing.agent_id.to_string()),
                        false,
                        true,
                    )
                } else {
                    (
                        None,
                        existing.target_department_id,
                        DesiredAgent::Fixed(existing.agent_id.to_string()),
                        false,
                        false,
                    )
                }
            }
        };
    let agent_matches = match &desired_agent {
        DesiredAgent::Fixed(id) => existing.agent_id.to_string() == *id,
        DesiredAgent::Candidate(candidate) => candidate
            .as_deref()
            .is_some_and(|id| existing.agent_id.to_string() == id),
    };
    let state_matches = existing.status == ConversationStatus::Transferred
        && existing.assignee_id.as_deref() == Some(actor.as_str())
        && existing.personal_owner_id == desired_owner
        && existing.target_department_id == desired_department
        && agent_matches
        && existing.assistant_after_first_message == desired_flag;
    if state_matches {
        ensure_active_contact(
            conn,
            org,
            &integration_text,
            &resolved.peer,
            resolved.phone.as_deref(),
            now,
        )?;
        return Ok(ActiveContactOpened {
            conversation_id: existing.id,
            outcome: ActiveContactOutcome::Unchanged,
            personal: desired_personal,
        });
    }
    match request.expected_version {
        Some(expected) if expected != existing.version => {
            return Err(DomainError::VersionConflict {
                entity: "conversation",
                id: existing.id.to_string(),
                expected,
                current: existing.version,
            }
            .into());
        }
        None if existing.status != ConversationStatus::Closed && existing.assignee_id.is_some() => {
            return Err(DomainError::VersionConflict {
                entity: "conversation",
                id: existing.id.to_string(),
                expected: 0,
                current: existing.version,
            }
            .into());
        }
        _ => {}
    }
    let actual_agent = match desired_agent {
        DesiredAgent::Fixed(id) => id,
        DesiredAgent::Candidate(candidate) => match candidate {
            Some(id) => id,
            None => ensure_no_assistant_anchor(conn, org, now)?,
        },
    };
    ensure_active_contact(
        conn,
        org,
        &integration_text,
        &resolved.peer,
        resolved.phone.as_deref(),
        now,
    )?;
    let text_id = existing.id.to_string();
    if existing.status == ConversationStatus::Closed {
        let reopened = reopen_conversation_conn(
            conn,
            org,
            &text_id,
            ReopenSource::Human {
                actor: &actor,
                message_id: None,
            },
            now,
            true,
        )?;
        if matches!(reopened, ReopenOutcome::NotReopened) {
            return Err(DomainError::ConversationClosed { id: text_id }.into());
        }
        let extra_changed = existing.target_department_id != desired_department
            || existing.agent_id.to_string() != actual_agent
            || existing.assistant_after_first_message != desired_flag;
        if extra_changed {
            conn.execute(
                "UPDATE conversations
                    SET target_department_id = ?3,
                        agent_id = ?4,
                        assistant_after_first_message = ?5,
                        version = version + 1,
                        updated_at = ?6
                  WHERE org_id = ?1 AND id = ?2",
                params![
                    org,
                    text_id,
                    desired_department.map(|value| value.to_string()),
                    actual_agent,
                    if desired_flag { 1 } else { 0 },
                    now,
                ],
            )
            .map_err(StoreError::from)?;
            publish_conversation(conn, org, &text_id, now)?;
        }
        let detail = audit_detail(
            ActiveContactOutcome::Reopened,
            &request.destination,
            desired_department.as_ref(),
            desired_personal,
            resolved.phone.as_deref(),
        );
        write_active_contact_audit(conn, org, &actor, &text_id, &detail, now)?;
        return Ok(ActiveContactOpened {
            conversation_id: existing.id,
            outcome: ActiveContactOutcome::Reopened,
            personal: desired_personal,
        });
    }
    let assigned_at = if existing.assignee_id.as_deref() == Some(actor.as_str())
        && existing.status == ConversationStatus::Transferred
    {
        existing.assigned_at
    } else {
        Some(now)
    };
    update_active_conversation(
        conn,
        org,
        &existing,
        &actor,
        assigned_at,
        desired_department,
        &actual_agent,
        desired_flag,
        now,
    )?;
    publish_assignment(
        conn,
        org,
        &text_id,
        &actor,
        assigned_at,
        desired_department.as_ref(),
        existing.assignee_id.as_deref(),
        existing.target_department_id.as_ref(),
        now,
    )?;
    let detail = audit_detail(
        ActiveContactOutcome::TakenOver,
        &request.destination,
        desired_department.as_ref(),
        desired_personal,
        resolved.phone.as_deref(),
    );
    write_active_contact_audit(conn, org, &actor, &text_id, &detail, now)?;
    Ok(ActiveContactOpened {
        conversation_id: existing.id,
        outcome: ActiveContactOutcome::TakenOver,
        personal: desired_personal,
    })
}
