use std::collections::{BTreeMap, BTreeSet};

use poph_types::{ConversationId, DepartmentId, IntegrationId, OrgId};
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, OptionalExtension, params_from_iter};
use serde_json::Value;

use crate::contact_names::details_are_empty;
use crate::error::{StoreError, TransitionOutcome};
use crate::model::ConversationStatus;

use super::contacts::{
    ContactAccess, Contacts, Params, channel_visible_condition, derive_label, fetch_avatar_version,
    org_visible_condition, origin_visible_condition, parse_configuration,
};
use super::conversations::operator_visibility_sql;

const LIMIT_RECENT_CONVERSATIONS: i64 = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactOriginDetail {
    pub integration_id: Option<IntegrationId>,
    pub external_key: String,
    pub label: String,
    pub kind: String,
    pub name: Option<String>,
    pub alias: Option<String>,
    pub phone: Option<String>,
    pub details_at: Option<i64>,
    pub avatar_version: Option<String>,
    pub first_contact_at: i64,
    pub last_contact_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactConversationItem {
    pub id: ConversationId,
    pub channel: String,
    pub integration_id: Option<IntegrationId>,
    pub status: ConversationStatus,
    pub last_message_at: Option<i64>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContactDetail {
    pub integration_id: Option<IntegrationId>,
    pub id: String,
    pub name: String,
    pub letter: String,
    pub phone: Option<String>,
    pub avatar_version: Option<String>,
    pub origins: Vec<ContactOriginDetail>,
    pub first_contact_at: i64,
    pub last_contact_at: i64,
    pub updated_at: i64,
    pub details: Option<Value>,
    pub details_at: Option<i64>,
    pub conversations: Vec<ContactConversationItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContactConversationAccess {
    Wide,
    Operator {
        actor_id: String,
        departments: Vec<DepartmentId>,
    },
}

struct OrgRow {
    id: String,
    name: String,
    letter: String,
    phone: Option<String>,
    first_contact_at: i64,
    last_contact_at: i64,
    updated_at: i64,
}

struct OrgOriginRow {
    integration_id: Option<IntegrationId>,
    label: String,
    kind: String,
    external_key: String,
    name: Option<String>,
    details_json: Option<String>,
    details_at: Option<i64>,
    alias: Option<String>,
    channel_phone: Option<String>,
    first_contact_at: i64,
    last_contact_at: i64,
    avatar_version: Option<String>,
}

struct ChannelRow {
    id: String,
    name: String,
    letter: String,
    phone: Option<String>,
    external_key: String,
    alias: Option<String>,
    integration_id: IntegrationId,
    integration_text: String,
    details_json: String,
    details_at: Option<i64>,
    first_contact_at: i64,
    last_contact_at: i64,
    updated_at: i64,
    kind: String,
    configuration: Value,
}

impl Contacts<'_> {
    pub fn detail(
        &self,
        org: OrgId,
        access: &ContactAccess,
        conversations: &ContactConversationAccess,
        contact_id: &str,
    ) -> TransitionOutcome<Option<ContactDetail>> {
        let text_org = org.to_string();
        let contact_id = contact_id.to_owned();
        let access = access.clone();
        let conversations = conversations.clone();
        self.0.read(move |conn| {
            if let Some(detail) = org_detail(conn, &text_org, &access, &conversations, &contact_id)?
            {
                return Ok(Some(detail));
            }
            channel_detail(conn, &text_org, &access, &conversations, &contact_id)
        })
    }
}

fn parse_details(raw: &str) -> Option<Value> {
    if details_are_empty(raw) {
        return None;
    }
    serde_json::from_str::<Value>(raw)
        .ok()
        .filter(Value::is_object)
}

fn load_org_row(
    conn: &Connection,
    org: &str,
    access: &ContactAccess,
    contact_id: &str,
) -> TransitionOutcome<Option<OrgRow>> {
    let mut params = Params::new();
    let org_mark = params.text(org);
    let id_mark = params.text(contact_id);
    let visible = org_visible_condition("oc", access, &mut params);
    let sql = format!(
        "SELECT oc.id, oc.name, oc.letter, oc.phone,
                oc.first_contact_at, oc.last_contact_at, oc.updated_at
           FROM org_contacts oc
          WHERE oc.org_id = {org_mark} AND oc.id = {id_mark} AND {visible}"
    );
    let row = conn
        .query_row(&sql, params_from_iter(params.values.iter()), |row| {
            Ok(OrgRow {
                id: row.get(0)?,
                name: row.get(1)?,
                letter: row.get(2)?,
                phone: row.get(3)?,
                first_contact_at: row.get(4)?,
                last_contact_at: row.get(5)?,
                updated_at: row.get(6)?,
            })
        })
        .optional()
        .map_err(StoreError::from)?;
    Ok(row)
}

fn load_org_origins(
    conn: &Connection,
    org: &str,
    access: &ContactAccess,
    contact_id: &str,
) -> TransitionOutcome<Vec<OrgOriginRow>> {
    let mut params = Params::new();
    let org_mark = params.text(org);
    let id_mark = params.text(contact_id);
    let visible = origin_visible_condition(access, &mut params);
    let sql = format!(
        "SELECT o.integration_id, o.label, o.kind, o.external_key,
                cc.display_name, cc.details_json, cc.details_at, cc.alias, cc.phone,
                o.first_contact_at, o.last_contact_at,
                i.kind, i.config_json,
                (SELECT av.version FROM contact_avatars av
                  WHERE av.org_id = o.org_id AND av.integration_id = o.integration_id
                    AND av.kind = 'contact' AND av.identity_key = o.external_key
                    AND av.state = 'ready'
                  LIMIT 1)
           FROM org_contact_origins o
           LEFT JOIN integrations i ON i.org_id = o.org_id AND i.id = o.integration_id
           LEFT JOIN agents a ON a.org_id = i.org_id AND a.id = i.agent_id
           LEFT JOIN channel_contacts cc
                  ON cc.org_id = o.org_id
                 AND cc.integration_id = o.integration_id
                 AND cc.external_key = o.external_key
          WHERE o.org_id = {org_mark} AND o.org_contact_id = {id_mark} AND {visible}
          ORDER BY o.last_contact_at DESC, o.id"
    );
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(params.values.iter()), |row| {
        let integration_raw: Option<String> = row.get(0)?;
        let stored_label: String = row.get(1)?;
        let stored_kind: String = row.get(2)?;
        let live_kind: Option<String> = row.get(11)?;
        let config_json: Option<String> = row.get(12)?;
        let kind = live_kind
            .filter(|value| !value.is_empty())
            .or_else(|| (!stored_kind.is_empty()).then_some(stored_kind))
            .unwrap_or_default();
        let label = if stored_label.is_empty() {
            let configuration = config_json
                .as_deref()
                .map(parse_configuration)
                .unwrap_or(Value::Null);
            derive_label(&configuration, &kind)
        } else {
            stored_label
        };
        Ok(OrgOriginRow {
            integration_id: integration_raw
                .as_deref()
                .and_then(|raw| raw.parse::<IntegrationId>().ok()),
            label,
            kind,
            external_key: row.get(3)?,
            name: row.get(4)?,
            details_json: row.get(5)?,
            details_at: row.get(6)?,
            alias: row.get(7)?,
            channel_phone: row.get(8)?,
            first_contact_at: row.get(9)?,
            last_contact_at: row.get(10)?,
            avatar_version: row.get(13)?,
        })
    })?;
    let mut origins = Vec::new();
    for row in rows {
        origins.push(row?);
    }
    Ok(origins)
}

fn origin_peers(
    origins: &[OrgOriginRow],
    contact_phone: Option<&str>,
) -> Vec<(IntegrationId, Vec<String>)> {
    let mut peers: BTreeMap<IntegrationId, BTreeSet<String>> = BTreeMap::new();
    for origin in origins {
        let Some(integration) = origin.integration_id else {
            continue;
        };
        let keys = peers.entry(integration).or_default();
        keys.insert(origin.external_key.clone());
        if let Some(alias) = origin.alias.as_deref().filter(|value| !value.is_empty()) {
            keys.insert(alias.to_owned());
        }
        if let Some(phone) = origin
            .channel_phone
            .as_deref()
            .filter(|value| !value.is_empty())
        {
            keys.insert(phone.to_owned());
        }
        if let Some(phone) = contact_phone.filter(|value| !value.is_empty()) {
            keys.insert(phone.to_owned());
        }
    }
    peers
        .into_iter()
        .map(|(integration, keys)| (integration, keys.into_iter().collect()))
        .collect()
}

fn channel_peers(
    integration: IntegrationId,
    external_key: &str,
    alias: Option<&str>,
    phone: Option<&str>,
) -> Vec<(IntegrationId, Vec<String>)> {
    let mut keys = BTreeSet::new();
    keys.insert(external_key.to_owned());
    if let Some(alias) = alias.filter(|value| !value.is_empty()) {
        keys.insert(alias.to_owned());
    }
    if let Some(phone) = phone.filter(|value| !value.is_empty()) {
        keys.insert(phone.to_owned());
    }
    vec![(integration, keys.into_iter().collect())]
}

fn candidate_newer(current: Option<i64>, candidate: Option<i64>, has_current: bool) -> bool {
    if !has_current {
        return true;
    }
    match (current, candidate) {
        (Some(left), Some(right)) => right > left,
        (None, Some(_)) => true,
        _ => false,
    }
}

fn recent_conversations(
    conn: &Connection,
    org: &str,
    peers: &[(IntegrationId, Vec<String>)],
    access: &ContactConversationAccess,
) -> TransitionOutcome<Vec<ContactConversationItem>> {
    if peers.is_empty() {
        return Ok(Vec::new());
    }
    let mut params = Params::new();
    let org_mark = params.text(org);
    let mut matching = Vec::with_capacity(peers.len());
    for (integration, keys) in peers {
        let integration_mark = params.text(&integration.to_string());
        let key_marks: Vec<String> = keys.iter().map(|key| params.text(key)).collect();
        matching.push(format!(
            "(c.integration_id = {integration_mark} AND c.external_peer IN ({}))",
            key_marks.join(", ")
        ));
    }
    let mut conditions = vec![
        format!("c.org_id = {org_mark}"),
        "c.channel <> 'internal'".to_owned(),
        format!("({})", matching.join(" OR ")),
    ];
    if let ContactConversationAccess::Operator {
        actor_id,
        departments,
    } = access
    {
        let actor_mark = params.text(actor_id);
        let department_marks = if departments.is_empty() {
            None
        } else {
            let marks: Vec<String> = departments
                .iter()
                .map(|department| params.text(&department.to_string()))
                .collect();
            Some(marks.join(", "))
        };
        conditions.push(operator_visibility_sql(
            "c",
            &actor_mark,
            department_marks.as_deref(),
        ));
    }
    let limit_mark = params.add(SqlValue::Integer(LIMIT_RECENT_CONVERSATIONS));
    let sql = format!(
        "SELECT c.id, c.channel, c.integration_id, c.status, c.last_message_at, c.created_at
           FROM conversations c
          WHERE {}
          ORDER BY COALESCE(c.last_message_at, c.created_at) DESC, c.id DESC
          LIMIT {limit_mark}",
        conditions.join(" AND ")
    );
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(params.values.iter()), |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, Option<i64>>(4)?,
            row.get::<_, i64>(5)?,
        ))
    })?;
    let mut items = Vec::new();
    for row in rows {
        let (id, channel, integration, status, last_message_at, created_at) = row?;
        let id = id
            .parse::<ConversationId>()
            .map_err(|_| StoreError::Internal(format!("malformed conversation id `{id}`")))?;
        let status = ConversationStatus::from_text(&status)?;
        let integration_id = integration
            .as_deref()
            .and_then(|raw| raw.parse::<IntegrationId>().ok());
        items.push(ContactConversationItem {
            id,
            channel,
            integration_id,
            status,
            last_message_at,
            created_at,
        });
    }
    Ok(items)
}

fn org_detail(
    conn: &Connection,
    org: &str,
    access: &ContactAccess,
    conversations: &ContactConversationAccess,
    contact_id: &str,
) -> TransitionOutcome<Option<ContactDetail>> {
    let Some(found) = load_org_row(conn, org, access, contact_id)? else {
        return Ok(None);
    };
    let origins = load_org_origins(conn, org, access, contact_id)?;
    let avatar_version = origins
        .iter()
        .find_map(|origin| origin.avatar_version.clone());
    let mut details: Option<Value> = None;
    let mut details_at: Option<i64> = None;
    for origin in &origins {
        let Some(raw) = origin.details_json.as_deref() else {
            continue;
        };
        let Some(value) = parse_details(raw) else {
            continue;
        };
        if candidate_newer(details_at, origin.details_at, details.is_some()) {
            details = Some(value);
            details_at = origin.details_at;
        }
    }
    if details.is_none() {
        details_at = None;
    }
    let peers = origin_peers(&origins, found.phone.as_deref());
    let recent = recent_conversations(conn, org, &peers, conversations)?;
    let origin_details = origins
        .into_iter()
        .map(|origin| ContactOriginDetail {
            integration_id: origin.integration_id,
            external_key: origin.external_key,
            label: origin.label,
            kind: origin.kind,
            name: origin.name,
            alias: origin.alias,
            phone: origin.channel_phone,
            details_at: origin.details_at,
            avatar_version: origin.avatar_version,
            first_contact_at: origin.first_contact_at,
            last_contact_at: origin.last_contact_at,
        })
        .collect();
    Ok(Some(ContactDetail {
        integration_id: None,
        id: found.id,
        name: found.name,
        letter: found.letter,
        phone: found.phone,
        avatar_version,
        origins: origin_details,
        first_contact_at: found.first_contact_at,
        last_contact_at: found.last_contact_at,
        updated_at: found.updated_at,
        details,
        details_at,
        conversations: recent,
    }))
}

fn load_channel_row(
    conn: &Connection,
    org: &str,
    access: &ContactAccess,
    contact_id: &str,
) -> TransitionOutcome<Option<ChannelRow>> {
    let mut params = Params::new();
    let org_mark = params.text(org);
    let id_mark = params.text(contact_id);
    let visible = channel_visible_condition("i", "a", access, &mut params);
    let sql = format!(
        "SELECT cc.id, cc.display_name, cc.letter, cc.phone, cc.external_key, cc.alias,
                cc.integration_id, cc.details_json, cc.details_at,
                COALESCE(cc.first_contact_at, cc.first_seen_at),
                COALESCE(cc.last_contact_at, cc.last_seen_at),
                cc.updated_at, i.kind, i.config_json
           FROM channel_contacts cc
           JOIN integrations i ON i.org_id = cc.org_id AND i.id = cc.integration_id
           JOIN agents a ON a.org_id = i.org_id AND a.id = i.agent_id
          WHERE cc.org_id = {org_mark} AND cc.id = {id_mark} AND {visible}"
    );
    type RawChannelRow = (
        String,
        String,
        String,
        Option<String>,
        String,
        Option<String>,
        String,
        String,
        Option<i64>,
        i64,
        i64,
        i64,
        String,
        String,
    );
    let raw: Option<RawChannelRow> = conn
        .query_row(&sql, params_from_iter(params.values.iter()), |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
                row.get(9)?,
                row.get(10)?,
                row.get(11)?,
                row.get(12)?,
                row.get(13)?,
            ))
        })
        .optional()
        .map_err(StoreError::from)?;
    let Some((
        id,
        name,
        letter,
        phone,
        external_key,
        alias,
        integration_raw,
        details_json,
        details_at,
        first_contact_at,
        last_contact_at,
        updated_at,
        kind,
        config_json,
    )) = raw
    else {
        return Ok(None);
    };
    let integration_id = integration_raw.parse::<IntegrationId>().map_err(|_| {
        StoreError::Internal(format!(
            "malformed integration id `{integration_raw}` on channel contact"
        ))
    })?;
    Ok(Some(ChannelRow {
        id,
        name,
        letter,
        phone,
        external_key,
        alias,
        integration_id,
        integration_text: integration_raw,
        details_json,
        details_at,
        first_contact_at,
        last_contact_at,
        updated_at,
        kind,
        configuration: parse_configuration(&config_json),
    }))
}

fn channel_detail(
    conn: &Connection,
    org: &str,
    access: &ContactAccess,
    conversations: &ContactConversationAccess,
    contact_id: &str,
) -> TransitionOutcome<Option<ContactDetail>> {
    let Some(found) = load_channel_row(conn, org, access, contact_id)? else {
        return Ok(None);
    };
    let avatar_version =
        fetch_avatar_version(conn, org, &found.integration_text, &found.external_key)?;
    let details = parse_details(&found.details_json);
    let details_at = details.as_ref().and(found.details_at);
    let label = derive_label(&found.configuration, &found.kind);
    let peers = channel_peers(
        found.integration_id,
        &found.external_key,
        found.alias.as_deref(),
        found.phone.as_deref(),
    );
    let recent = recent_conversations(conn, org, &peers, conversations)?;
    let origin_name = Some(found.name.clone());
    Ok(Some(ContactDetail {
        integration_id: Some(found.integration_id),
        id: found.id,
        name: found.name,
        letter: found.letter,
        phone: found.phone.clone(),
        avatar_version: avatar_version.clone(),
        origins: vec![ContactOriginDetail {
            integration_id: Some(found.integration_id),
            external_key: found.external_key,
            label,
            kind: found.kind,
            name: origin_name,
            alias: found.alias,
            phone: found.phone,
            details_at: found.details_at,
            avatar_version,
            first_contact_at: found.first_contact_at,
            last_contact_at: found.last_contact_at,
        }],
        first_contact_at: found.first_contact_at,
        last_contact_at: found.last_contact_at,
        updated_at: found.updated_at,
        details,
        details_at,
        conversations: recent,
    }))
}
