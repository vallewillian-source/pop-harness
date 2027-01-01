use std::collections::BTreeSet;

use poph_types::{DepartmentId, DomainError, IntegrationId, OrgId};
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, OptionalExtension, Row, params_from_iter};
use serde_json::{Value, json};

use crate::Store;
use crate::contact_names::{
    self, LIMIT_NAME, channel_display_name, clean_name, clean_text, digits_only,
    is_excluded_external_key, letter_for, name_is_phone, normalize_key, normalize_phone,
    normalize_search, sanitize_details, sort_key_for,
};
use crate::error::{StoreError, TransitionOutcome};
use crate::repos::org_events::{EVENT_CONTACTS_CHANGED, write as write_org_event};

pub const EVENT_WINDOW_MS: i64 = 5_000;
pub const DEFAULT_LIST_LIMIT: u32 = 100;
pub const MAX_LIST_LIMIT: u32 = 200;
const RESERVED_SLUGS_SQL: &str = "'internal-chat', 'no-assistant'";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum AddressBookName {
    #[default]
    Keep,
    Clear,
    Set(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObservationSource {
    AddressBookEvent,
    Snapshot,
    Message,
    Profile,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContactObservation {
    pub external_key: String,
    pub phone: Option<String>,
    pub alias: Option<String>,
    pub address_book_name: AddressBookName,
    pub business_name: Option<String>,
    pub profile_name: Option<String>,
    pub details: Option<Value>,
    pub source: ObservationSource,
    pub line_phone: Option<String>,
    pub observed_at: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ContactBatchReport {
    pub processed: usize,
    pub created: usize,
    pub updated: usize,
    pub merged: usize,
    pub org_changed: bool,
}

#[derive(Debug, Clone)]
pub struct InboundContact<'a> {
    pub org_id: OrgId,
    pub integration_id: IntegrationId,
    pub external_key: &'a str,
    pub phone: Option<&'a str>,
    pub alias: Option<&'a str>,
    pub profile_name: Option<&'a str>,
    pub line_phone: Option<&'a str>,
    pub observed_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactAccess {
    pub actor_id: String,
    pub departments: Option<Vec<DepartmentId>>,
}

impl ContactAccess {
    pub fn wide(actor_id: impl Into<String>) -> Self {
        Self {
            actor_id: actor_id.into(),
            departments: None,
        }
    }

    pub fn operator(actor_id: impl Into<String>, departments: Vec<DepartmentId>) -> Self {
        Self {
            actor_id: actor_id.into(),
            departments: Some(departments),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContactListFilter {
    pub integration_id: Option<IntegrationId>,
    pub query: Option<String>,
    pub offset: u32,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactOrigin {
    pub integration_id: Option<IntegrationId>,
    pub external_key: String,
    pub label: String,
    pub kind: String,
    pub avatar_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactListItem {
    pub id: String,
    pub name: String,
    pub letter: String,
    pub phone: Option<String>,
    pub avatar_version: Option<String>,
    pub origins: Vec<ContactOrigin>,
    pub last_contact_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactLetter {
    pub letter: String,
    pub count: u64,
    pub offset: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactList {
    pub items: Vec<ContactListItem>,
    pub total: u64,
    pub letters: Vec<ContactLetter>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactSyncState {
    pub state: String,
    pub paused: bool,
    pub ignore_before: Option<i64>,
    pub last_completed_at: Option<i64>,
    pub total: u64,
    pub hidden: u64,
    pub error_code: Option<String>,
    pub requested_at: Option<i64>,
    pub lease_until: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncReservation {
    pub token: String,
    pub lease_until: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LineChangeReport {
    pub deleted: usize,
    pub filled: usize,
    pub ignore_before: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncCompletion<'a> {
    pub ok: bool,
    pub total: u32,
    pub hidden: u32,
    pub error_code: Option<&'a str>,
}

pub(crate) struct Params {
    pub(crate) values: Vec<SqlValue>,
}

impl Params {
    pub(crate) fn new() -> Self {
        Self { values: Vec::new() }
    }

    pub(crate) fn add(&mut self, value: SqlValue) -> String {
        self.values.push(value);
        format!("?{}", self.values.len())
    }

    pub(crate) fn text(&mut self, value: &str) -> String {
        self.add(SqlValue::Text(value.to_owned()))
    }
}

struct ChannelInfo {
    kind: String,
    label: String,
    owner_actor_id: Option<String>,
}

pub(crate) fn derive_label(configuration: &Value, kind: &str) -> String {
    for key in ["label", "name", "evolution_instance_name"] {
        if let Some(value) = configuration.get(key).and_then(Value::as_str)
            && let Some(clean) = clean_text(value, LIMIT_NAME)
        {
            return clean;
        }
    }
    let clean = clean_text(kind, LIMIT_NAME).unwrap_or_default();
    if clean.is_empty() {
        "channel".to_owned()
    } else {
        clean
    }
}

pub(crate) fn parse_configuration(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap_or(Value::Null)
}

fn load_channel(
    conn: &Connection,
    org: &str,
    integration: &str,
) -> TransitionOutcome<Option<ChannelInfo>> {
    let row: Option<(String, String, Option<String>)> = conn
        .query_row(
            "SELECT kind, config_json, owner_actor_id FROM integrations
              WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![org, integration],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(StoreError::from)?;
    Ok(row.map(|(kind, config_json, owner_actor_id)| {
        let configuration = parse_configuration(&config_json);
        let label = derive_label(&configuration, &kind);
        ChannelInfo {
            kind,
            label,
            owner_actor_id,
        }
    }))
}

fn channel_not_found(integration: &str) -> StoreError {
    StoreError::Domain(DomainError::NotFound {
        entity: "integration",
        id: integration.to_owned(),
    })
}

fn department_expression(integration_alias: &str, agent_alias: &str) -> String {
    format!(
        "(CASE
            WHEN {agent_alias}.slug NOT IN ({RESERVED_SLUGS_SQL})
                THEN {agent_alias}.default_department_id
            WHEN json_valid({integration_alias}.config_json)
                 AND json_type({integration_alias}.config_json, '$.department_id') = 'text'
                THEN json_extract({integration_alias}.config_json, '$.department_id')
            ELSE NULL
        END)"
    )
}

fn company_visible_condition(
    integration_alias: &str,
    agent_alias: &str,
    access: &ContactAccess,
    params: &mut Params,
) -> String {
    match &access.departments {
        None => "1 = 1".to_owned(),
        Some(departments) => {
            let expression = department_expression(integration_alias, agent_alias);
            if departments.is_empty() {
                format!("({expression} IS NULL)")
            } else {
                let marks: Vec<String> = departments
                    .iter()
                    .map(|department| params.text(&department.to_string()))
                    .collect();
                format!(
                    "({expression} IS NULL OR {expression} IN ({}))",
                    marks.join(", ")
                )
            }
        }
    }
}

pub(crate) fn channel_visible_condition(
    integration_alias: &str,
    agent_alias: &str,
    access: &ContactAccess,
    params: &mut Params,
) -> String {
    let actor = params.text(&access.actor_id);
    let company = company_visible_condition(integration_alias, agent_alias, access, params);
    format!(
        "({integration_alias}.owner_actor_id = {actor}
          OR ({integration_alias}.owner_actor_id IS NULL AND ({company})))"
    )
}

pub(crate) fn org_visible_condition(
    contact_alias: &str,
    access: &ContactAccess,
    params: &mut Params,
) -> String {
    match &access.departments {
        None => format!(
            "EXISTS (
                SELECT 1 FROM org_contact_origins o
                LEFT JOIN integrations i ON i.org_id = o.org_id AND i.id = o.integration_id
                WHERE o.org_id = {contact_alias}.org_id
                  AND o.org_contact_id = {contact_alias}.id
                  AND (o.integration_id IS NULL OR i.owner_actor_id IS NULL)
            )"
        ),
        Some(_) => {
            let company = company_visible_condition("i", "a", access, params);
            format!(
                "EXISTS (
                    SELECT 1 FROM org_contact_origins o
                    JOIN integrations i ON i.org_id = o.org_id AND i.id = o.integration_id
                    JOIN agents a ON a.org_id = i.org_id AND a.id = i.agent_id
                    WHERE o.org_id = {contact_alias}.org_id
                      AND o.org_contact_id = {contact_alias}.id
                      AND i.owner_actor_id IS NULL
                      AND ({company})
                )"
            )
        }
    }
}

pub(crate) fn origin_visible_condition(access: &ContactAccess, params: &mut Params) -> String {
    match &access.departments {
        None => "(o.integration_id IS NULL OR i.owner_actor_id IS NULL)".to_owned(),
        Some(_) => {
            let company = company_visible_condition("i", "a", access, params);
            format!(
                "(o.integration_id IS NOT NULL
                  AND i.owner_actor_id IS NULL
                  AND ({company}))"
            )
        }
    }
}

fn search_condition(
    prefix: &str,
    phone_expression: &str,
    query: &str,
    params: &mut Params,
) -> String {
    let normalized = normalize_search(query);
    let digits = digits_only(query);
    let name_mark = params.text(&normalized);
    let digits_mark = params.text(&digits);
    format!(
        "(instr({prefix}.sort_key, {name_mark}) > 0
          OR ({digits_mark} <> '' AND instr(COALESCE({phone_expression}, ''), {digits_mark}) > 0))"
    )
}

fn clamp_limit(limit: u32) -> i64 {
    if limit == 0 {
        i64::from(DEFAULT_LIST_LIMIT)
    } else {
        i64::from(limit.min(MAX_LIST_LIMIT))
    }
}

fn letters_from_rows(rows: Vec<(String, i64)>) -> (Vec<ContactLetter>, u64) {
    let mut offset = 0u64;
    let mut letters = Vec::with_capacity(rows.len());
    for (letter, count) in rows {
        let count = u64::try_from(count).unwrap_or(0);
        letters.push(ContactLetter {
            letter,
            count,
            offset,
        });
        offset += count;
    }
    (letters, offset)
}

fn fetch_letters(
    conn: &Connection,
    sql: &str,
    params: &Params,
) -> TransitionOutcome<Vec<ContactLetter>> {
    let mut statement = conn.prepare(sql)?;
    let rows = statement.query_map(params_from_iter(params.values.iter()), |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })?;
    let mut collected = Vec::new();
    for row in rows {
        collected.push(row?);
    }
    Ok(letters_from_rows(collected).0)
}

fn fetch_total(conn: &Connection, sql: &str, params: &Params) -> TransitionOutcome<u64> {
    let total: i64 = conn.query_row(sql, params_from_iter(params.values.iter()), |row| {
        row.get(0)
    })?;
    Ok(u64::try_from(total).unwrap_or(0))
}

pub(crate) fn fetch_avatar_version(
    conn: &Connection,
    org: &str,
    integration: &str,
    identity_key: &str,
) -> TransitionOutcome<Option<String>> {
    let version: Option<Option<String>> = conn
        .query_row(
            "SELECT version FROM contact_avatars
              WHERE org_id = ?1 AND integration_id = ?2 AND kind = 'contact'
                AND identity_key = ?3 AND state = 'ready'
              LIMIT 1",
            rusqlite::params![org, integration, identity_key],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    Ok(version.flatten())
}

fn channel_list(
    conn: &Connection,
    org: &str,
    access: &ContactAccess,
    filter: &ContactListFilter,
    integration: &str,
) -> TransitionOutcome<ContactList> {
    let mut base = Params::new();
    let org_mark = base.text(org);
    let integration_mark = base.text(integration);
    let visible = channel_visible_condition("i", "a", access, &mut base);
    let mut conditions = vec![
        format!("cc.org_id = {org_mark}"),
        format!("cc.integration_id = {integration_mark}"),
        visible,
        "(cc.phone IS NOT NULL
          OR EXISTS (
              SELECT 1 FROM conversations c
               WHERE c.org_id = cc.org_id
                 AND c.integration_id = cc.integration_id
                 AND c.external_peer = cc.external_key
          ))"
        .to_owned(),
    ];
    if let Some(query) = filter
        .query
        .as_deref()
        .filter(|text| !text.trim().is_empty())
    {
        conditions.push(search_condition("cc", "cc.phone", query, &mut base));
    }
    let from = "FROM channel_contacts cc
        JOIN integrations i ON i.org_id = cc.org_id AND i.id = cc.integration_id
        JOIN agents a ON a.org_id = i.org_id AND a.id = i.agent_id";
    let where_clause = conditions.join(" AND ");
    let total_sql = format!("SELECT COUNT(*) {from} WHERE {where_clause}");
    let total = fetch_total(conn, &total_sql, &base)?;
    let letters_sql = format!(
        "SELECT cc.letter, COUNT(*) {from} WHERE {where_clause}
         GROUP BY cc.letter
         ORDER BY CASE WHEN cc.letter = '#' THEN 1 ELSE 0 END, cc.letter"
    );
    let letters = fetch_letters(conn, &letters_sql, &base)?;

    let mut page = Params::new();
    page.values = base.values.clone();
    let limit_mark = page.add(SqlValue::Integer(clamp_limit(filter.limit)));
    let offset_mark = page.add(SqlValue::Integer(i64::from(filter.offset)));
    let items_sql = format!(
        "SELECT cc.id, cc.display_name, cc.letter, cc.phone, cc.external_key,
                COALESCE(cc.last_contact_at, cc.last_seen_at), i.kind, i.config_json
         {from}
         WHERE {where_clause}
         ORDER BY CASE WHEN cc.letter = '#' THEN 1 ELSE 0 END, cc.letter, cc.sort_key, cc.id
         LIMIT {limit_mark} OFFSET {offset_mark}"
    );
    let mut statement = conn.prepare(&items_sql)?;
    let rows = statement.query_map(params_from_iter(page.values.iter()), |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, Option<String>>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, i64>(5)?,
            row.get::<_, String>(6)?,
            row.get::<_, String>(7)?,
        ))
    })?;
    let mut items = Vec::new();
    for row in rows {
        let (id, name, letter, phone, external_key, last_contact_at, kind, config_json) = row?;
        let configuration = parse_configuration(&config_json);
        let label = derive_label(&configuration, &kind);
        let integration_id = integration.parse::<IntegrationId>().ok();
        let avatar_version = fetch_avatar_version(conn, org, integration, &external_key)?;
        items.push(ContactListItem {
            id,
            name,
            letter,
            phone,
            avatar_version: avatar_version.clone(),
            origins: vec![ContactOrigin {
                integration_id,
                external_key,
                label,
                kind,
                avatar_version,
            }],
            last_contact_at,
        });
    }
    Ok(ContactList {
        items,
        total,
        letters,
    })
}

fn org_list(
    conn: &Connection,
    org: &str,
    access: &ContactAccess,
    filter: &ContactListFilter,
) -> TransitionOutcome<ContactList> {
    let mut base = Params::new();
    let org_mark = base.text(org);
    let visible = org_visible_condition("oc", access, &mut base);
    let mut conditions = vec![format!("oc.org_id = {org_mark}"), visible];
    if let Some(query) = filter
        .query
        .as_deref()
        .filter(|text| !text.trim().is_empty())
    {
        conditions.push(search_condition("oc", "oc.phone", query, &mut base));
    }
    let where_clause = conditions.join(" AND ");
    let total_sql = format!("SELECT COUNT(*) FROM org_contacts oc WHERE {where_clause}");
    let total = fetch_total(conn, &total_sql, &base)?;
    let letters_sql = format!(
        "SELECT oc.letter, COUNT(*) FROM org_contacts oc WHERE {where_clause}
         GROUP BY oc.letter
         ORDER BY CASE WHEN oc.letter = '#' THEN 1 ELSE 0 END, oc.letter"
    );
    let letters = fetch_letters(conn, &letters_sql, &base)?;

    let mut page = Params::new();
    page.values = base.values.clone();
    let limit_mark = page.add(SqlValue::Integer(clamp_limit(filter.limit)));
    let offset_mark = page.add(SqlValue::Integer(i64::from(filter.offset)));
    let items_sql = format!(
        "SELECT oc.id, oc.name, oc.letter, oc.phone, oc.last_contact_at
         FROM org_contacts oc
         WHERE {where_clause}
         ORDER BY CASE WHEN oc.letter = '#' THEN 1 ELSE 0 END, oc.letter, oc.sort_key, oc.id
         LIMIT {limit_mark} OFFSET {offset_mark}"
    );
    let mut statement = conn.prepare(&items_sql)?;
    let rows = statement.query_map(params_from_iter(page.values.iter()), |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, Option<String>>(3)?,
            row.get::<_, i64>(4)?,
        ))
    })?;
    let mut collected = Vec::new();
    for row in rows {
        collected.push(row?);
    }
    let mut items = Vec::with_capacity(collected.len());
    for (id, name, letter, phone, last_contact_at) in collected {
        let origins = org_origins(conn, org, access, &id)?;
        let avatar_version = origins
            .iter()
            .find_map(|origin| origin.avatar_version.clone());
        items.push(ContactListItem {
            id,
            name,
            letter,
            phone,
            avatar_version,
            origins,
            last_contact_at,
        });
    }
    Ok(ContactList {
        items,
        total,
        letters,
    })
}

fn org_origins(
    conn: &Connection,
    org: &str,
    access: &ContactAccess,
    contact_id: &str,
) -> TransitionOutcome<Vec<ContactOrigin>> {
    let mut params = Params::new();
    let org_mark = params.text(org);
    let contact_mark = params.text(contact_id);
    let visible = origin_visible_condition(access, &mut params);
    let sql = format!(
        "SELECT o.integration_id, o.external_key, o.label, o.kind, i.kind, i.config_json,
                (SELECT a.version FROM contact_avatars a
                  WHERE a.org_id = o.org_id AND a.integration_id = o.integration_id
                    AND a.kind = 'contact' AND a.identity_key = o.external_key
                    AND a.state = 'ready'
                  LIMIT 1)
         FROM org_contact_origins o
         LEFT JOIN integrations i ON i.org_id = o.org_id AND i.id = o.integration_id
         LEFT JOIN agents a ON a.org_id = i.org_id AND a.id = i.agent_id
         WHERE o.org_id = {org_mark} AND o.org_contact_id = {contact_mark} AND {visible}
         ORDER BY o.last_contact_at DESC, o.id"
    );
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(params.values.iter()), |row| {
        Ok((
            row.get::<_, Option<String>>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, Option<String>>(4)?,
            row.get::<_, Option<String>>(5)?,
            row.get::<_, Option<String>>(6)?,
        ))
    })?;
    let mut origins = Vec::new();
    for row in rows {
        let (
            integration_raw,
            external_key,
            stored_label,
            stored_kind,
            live_kind,
            config_json,
            avatar,
        ) = row?;
        let integration_id = integration_raw.and_then(|raw| raw.parse::<IntegrationId>().ok());
        let kind = live_kind
            .or_else(|| (!stored_kind.is_empty()).then_some(stored_kind))
            .unwrap_or_default();
        let label = if stored_label.is_empty() {
            let configuration = config_json
                .map(|raw| parse_configuration(&raw))
                .unwrap_or(Value::Null);
            derive_label(&configuration, &kind)
        } else {
            stored_label
        };
        origins.push(ContactOrigin {
            integration_id,
            external_key,
            label,
            kind,
            avatar_version: avatar,
        });
    }
    Ok(origins)
}

const CHANNEL_COLUMNS: &str = "id, external_key, line_phone, line_phone_at, phone, alias,
    address_book_name, address_book_name_at, business_name, business_name_at,
    profile_name, profile_name_at, display_name, letter, sort_key, details_json, details_at,
    first_seen_at, last_seen_at, created_at, updated_at, first_contact_at, last_contact_at";

#[derive(Debug, Clone, PartialEq, Eq)]
struct ChannelState {
    id: String,
    external_key: String,
    line_phone: Option<String>,
    line_phone_at: Option<i64>,
    phone: Option<String>,
    alias: Option<String>,
    address_book_name: Option<String>,
    address_book_name_at: Option<i64>,
    business_name: Option<String>,
    business_name_at: Option<i64>,
    profile_name: Option<String>,
    profile_name_at: Option<i64>,
    display_name: String,
    letter: String,
    sort_key: String,
    details_json: String,
    details_at: Option<i64>,
    first_seen_at: i64,
    last_seen_at: i64,
    created_at: i64,
    updated_at: i64,
    first_contact_at: Option<i64>,
    last_contact_at: Option<i64>,
}

impl ChannelState {
    fn row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            external_key: row.get(1)?,
            line_phone: row.get(2)?,
            line_phone_at: row.get(3)?,
            phone: row.get(4)?,
            alias: row.get(5)?,
            address_book_name: row.get(6)?,
            address_book_name_at: row.get(7)?,
            business_name: row.get(8)?,
            business_name_at: row.get(9)?,
            profile_name: row.get(10)?,
            profile_name_at: row.get(11)?,
            display_name: row.get(12)?,
            letter: row.get(13)?,
            sort_key: row.get(14)?,
            details_json: row.get(15)?,
            details_at: row.get(16)?,
            first_seen_at: row.get(17)?,
            last_seen_at: row.get(18)?,
            created_at: row.get(19)?,
            updated_at: row.get(20)?,
            first_contact_at: row.get(21)?,
            last_contact_at: row.get(22)?,
        })
    }

    fn same_content(&self, other: &Self) -> bool {
        self.external_key == other.external_key
            && self.line_phone == other.line_phone
            && self.line_phone_at == other.line_phone_at
            && self.phone == other.phone
            && self.alias == other.alias
            && self.address_book_name == other.address_book_name
            && self.address_book_name_at == other.address_book_name_at
            && self.business_name == other.business_name
            && self.business_name_at == other.business_name_at
            && self.profile_name == other.profile_name
            && self.profile_name_at == other.profile_name_at
            && self.display_name == other.display_name
            && self.letter == other.letter
            && self.sort_key == other.sort_key
            && self.details_json == other.details_json
            && self.details_at == other.details_at
            && self.first_seen_at == other.first_seen_at
            && self.last_seen_at == other.last_seen_at
            && self.first_contact_at == other.first_contact_at
            && self.last_contact_at == other.last_contact_at
    }
}

struct ApplyContext<'a> {
    org: &'a str,
    integration: &'a str,
    channel: &'a ChannelInfo,
    now: i64,
}

#[derive(Debug, Clone, Copy, Default)]
struct ApplyOne {
    changed: bool,
    created: bool,
    updated: bool,
    merged: usize,
    org_changed: bool,
}

fn load_matching_channels(
    conn: &Connection,
    org: &str,
    integration: &str,
    keys: &BTreeSet<String>,
) -> TransitionOutcome<Vec<ChannelState>> {
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let mut params = Params::new();
    let mut selects = Vec::with_capacity(3);
    for column in ["external_key", "phone", "alias"] {
        let org_mark = params.text(org);
        let integration_mark = params.text(integration);
        let marks: Vec<String> = keys.iter().map(|key| params.text(key)).collect();
        let list = marks.join(", ");
        selects.push(format!(
            "SELECT {CHANNEL_COLUMNS} FROM channel_contacts
              WHERE org_id = {org_mark} AND integration_id = {integration_mark}
                AND {column} IN ({list})"
        ));
    }
    let sql = format!("{} ORDER BY created_at, id", selects.join(" UNION "));
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(params.values.iter()), ChannelState::row)?;
    let mut states = Vec::new();
    for row in rows {
        states.push(row?);
    }
    Ok(states)
}

pub(crate) fn saved_candidate_better(
    name: &Option<String>,
    at: Option<i64>,
    other_name: &Option<String>,
    other_at: Option<i64>,
) -> bool {
    let empty = name.is_none() && at.is_none();
    let other_empty = other_name.is_none() && other_at.is_none();
    if empty {
        return false;
    }
    if other_empty {
        return true;
    }
    match (at, other_at) {
        (Some(left), Some(right)) => {
            left > right || (left == right && name.is_some() && other_name.is_none())
        }
        (Some(_), None) => true,
        (None, Some(_)) => false,
        (None, None) => name.is_some() && other_name.is_none(),
    }
}

fn timestamped_better(at: Option<i64>, other_at: Option<i64>) -> bool {
    match (at, other_at) {
        (Some(left), Some(right)) => left > right,
        (Some(_), None) => true,
        (None, Some(_)) => false,
        (None, None) => false,
    }
}

fn merge_saved(
    base_name: &mut Option<String>,
    base_at: &mut Option<i64>,
    other_name: &Option<String>,
    other_at: Option<i64>,
) {
    if saved_candidate_better(other_name, other_at, base_name, *base_at) {
        *base_name = other_name.clone();
        *base_at = other_at;
    }
}

fn merge_timestamped(
    base: &mut Option<String>,
    base_at: &mut Option<i64>,
    other: &Option<String>,
    other_at: Option<i64>,
) {
    if other.is_none() {
        return;
    }
    if timestamped_better(other_at, *base_at) || (*base_at == other_at && base.is_none()) {
        *base = other.clone();
        *base_at = other_at;
    }
}

fn merge_states(base: &mut ChannelState, other: &ChannelState) {
    if base.phone.is_none() {
        base.phone = other.phone.clone();
    }
    if base.alias.is_none() {
        base.alias = other.alias.clone();
    }
    merge_saved(
        &mut base.address_book_name,
        &mut base.address_book_name_at,
        &other.address_book_name,
        other.address_book_name_at,
    );
    merge_timestamped(
        &mut base.business_name,
        &mut base.business_name_at,
        &other.business_name,
        other.business_name_at,
    );
    merge_timestamped(
        &mut base.profile_name,
        &mut base.profile_name_at,
        &other.profile_name,
        other.profile_name_at,
    );
    if other.details_json != "{}"
        && (base.details_json == "{}"
            || timestamped_better(other.details_at, base.details_at)
            || (other.details_at == base.details_at && base.details_at.is_some()))
    {
        base.details_json = other.details_json.clone();
        base.details_at = other.details_at;
    }
    merge_timestamped(
        &mut base.line_phone,
        &mut base.line_phone_at,
        &other.line_phone,
        other.line_phone_at,
    );
    base.first_seen_at = base.first_seen_at.min(other.first_seen_at);
    base.last_seen_at = base.last_seen_at.max(other.last_seen_at);
    base.first_contact_at = merge_contact_date(base.first_contact_at, other.first_contact_at, true);
    base.last_contact_at = merge_contact_date(base.last_contact_at, other.last_contact_at, false);
    base.created_at = base.created_at.min(other.created_at);
    base.updated_at = base.updated_at.max(other.updated_at);
}

fn merge_contact_date(base: Option<i64>, other: Option<i64>, first: bool) -> Option<i64> {
    match (base, other) {
        (Some(left), Some(right)) => Some(if first {
            left.min(right)
        } else {
            left.max(right)
        }),
        (Some(left), None) => Some(left),
        (None, Some(right)) => Some(right),
        (None, None) => None,
    }
}

fn finish_state(state: &mut ChannelState) {
    let display = channel_display_name(
        state.address_book_name.as_deref(),
        state.business_name.as_deref(),
        state.profile_name.as_deref(),
        state.phone.as_deref(),
        &state.external_key,
    );
    let sort_key = sort_key_for(&display);
    let letter = letter_for(&sort_key);
    state.display_name = display;
    state.sort_key = sort_key;
    state.letter = letter;
}

fn insert_channel_state(
    conn: &Connection,
    ctx: &ApplyContext<'_>,
    state: &ChannelState,
) -> TransitionOutcome<()> {
    conn.execute(
        "INSERT INTO channel_contacts
            (id, org_id, integration_id, external_key, line_phone, line_phone_at, phone, alias,
             address_book_name, address_book_name_at, business_name, business_name_at,
             profile_name, profile_name_at, display_name, letter, sort_key, details_json,
             details_at, first_seen_at, last_seen_at, created_at, updated_at,
             first_contact_at, last_contact_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                 ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25)",
        rusqlite::params![
            state.id,
            ctx.org,
            ctx.integration,
            state.external_key,
            state.line_phone,
            state.line_phone_at,
            state.phone,
            state.alias,
            state.address_book_name,
            state.address_book_name_at,
            state.business_name,
            state.business_name_at,
            state.profile_name,
            state.profile_name_at,
            state.display_name,
            state.letter,
            state.sort_key,
            state.details_json,
            state.details_at,
            state.first_seen_at,
            state.last_seen_at,
            state.created_at,
            state.updated_at,
            state.first_contact_at,
            state.last_contact_at,
        ],
    )
    .map_err(|error| StoreError::from_write("channel_contacts", error))?;
    Ok(())
}

fn update_channel_state(
    conn: &Connection,
    ctx: &ApplyContext<'_>,
    state: &ChannelState,
) -> TransitionOutcome<()> {
    conn.execute(
        "UPDATE channel_contacts
            SET external_key = ?4, line_phone = ?5, line_phone_at = ?6, phone = ?7, alias = ?8,
                address_book_name = ?9, address_book_name_at = ?10, business_name = ?11,
                business_name_at = ?12, profile_name = ?13, profile_name_at = ?14,
                display_name = ?15, letter = ?16, sort_key = ?17, details_json = ?18,
                details_at = ?19, first_seen_at = ?20, last_seen_at = ?21, updated_at = ?22,
                first_contact_at = ?23, last_contact_at = ?24
          WHERE org_id = ?1 AND integration_id = ?2 AND id = ?3",
        rusqlite::params![
            ctx.org,
            ctx.integration,
            state.id,
            state.external_key,
            state.line_phone,
            state.line_phone_at,
            state.phone,
            state.alias,
            state.address_book_name,
            state.address_book_name_at,
            state.business_name,
            state.business_name_at,
            state.profile_name,
            state.profile_name_at,
            state.display_name,
            state.letter,
            state.sort_key,
            state.details_json,
            state.details_at,
            state.first_seen_at,
            state.last_seen_at,
            state.updated_at,
            state.first_contact_at,
            state.last_contact_at,
        ],
    )
    .map_err(|error| StoreError::from_write("channel_contacts", error))?;
    Ok(())
}

#[derive(Debug, Clone)]
struct OriginRow {
    id: String,
    org_contact_id: String,
    first_contact_at: i64,
    last_contact_at: i64,
    label: String,
    kind: String,
}

fn load_origins_for_key(
    conn: &Connection,
    org: &str,
    integration: &str,
    external_key: &str,
) -> TransitionOutcome<Vec<OriginRow>> {
    let mut statement = conn.prepare(
        "SELECT id, org_contact_id, first_contact_at, last_contact_at, label, kind
           FROM org_contact_origins
          WHERE org_id = ?1 AND integration_id = ?2 AND external_key = ?3
          ORDER BY id",
    )?;
    let rows = statement.query_map(rusqlite::params![org, integration, external_key], |row| {
        Ok(OriginRow {
            id: row.get(0)?,
            org_contact_id: row.get(1)?,
            first_contact_at: row.get(2)?,
            last_contact_at: row.get(3)?,
            label: row.get(4)?,
            kind: row.get(5)?,
        })
    })?;
    let mut origins = Vec::new();
    for row in rows {
        origins.push(row?);
    }
    Ok(origins)
}

fn find_origin_id(
    conn: &Connection,
    org: &str,
    org_contact_id: &str,
    integration: &str,
    external_key: &str,
) -> TransitionOutcome<Option<String>> {
    let id = conn
        .query_row(
            "SELECT id FROM org_contact_origins
              WHERE org_id = ?1 AND org_contact_id = ?2
                AND integration_id = ?3 AND external_key = ?4
              LIMIT 1",
            rusqlite::params![org, org_contact_id, integration, external_key],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    Ok(id)
}

fn touch_origin_dates(
    conn: &Connection,
    org: &str,
    origin_id: &str,
    first: i64,
    last: i64,
    now: i64,
) -> TransitionOutcome<bool> {
    let changed = conn.execute(
        "UPDATE org_contact_origins
            SET first_contact_at = MIN(first_contact_at, ?3),
                last_contact_at = MAX(last_contact_at, ?4)
          WHERE org_id = ?1 AND id = ?2
            AND (first_contact_at > ?3 OR last_contact_at < ?4)",
        rusqlite::params![org, origin_id, first, last],
    )?;
    let _ = now;
    Ok(changed > 0)
}

fn find_org_contact_by_identity(
    conn: &Connection,
    org: &str,
    identity: &str,
    exclude: Option<&str>,
) -> TransitionOutcome<Option<String>> {
    let id = conn
        .query_row(
            "SELECT id FROM org_contacts
              WHERE org_id = ?1 AND identity = ?2 AND (?3 IS NULL OR id <> ?3)
              LIMIT 1",
            rusqlite::params![org, identity, exclude],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    Ok(id)
}

fn create_or_touch_org_contact(
    conn: &Connection,
    ctx: &ApplyContext<'_>,
    state: &ChannelState,
) -> TransitionOutcome<(String, bool, bool)> {
    let identity = match state.phone.as_deref() {
        Some(phone) => format!("phone:{phone}"),
        None => format!("channel:{}:{}", ctx.integration, state.external_key),
    };
    let existing: Option<(String, i64, i64, i64, Option<String>)> = conn
        .query_row(
            "SELECT id, first_contact_at, last_contact_at, updated_at, phone
               FROM org_contacts WHERE org_id = ?1 AND identity = ?2",
            rusqlite::params![ctx.org, identity],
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
    if let Some((id, first, last, _updated_at, phone)) = existing {
        let merged_first = state
            .first_contact_at
            .map_or(first, |value| first.min(value));
        let merged_last = state.last_contact_at.map_or(last, |value| last.max(value));
        let merged_phone = phone.clone().or_else(|| state.phone.clone());
        let changed = merged_first != first || merged_last != last || merged_phone != phone;
        if changed {
            conn.execute(
                "UPDATE org_contacts
                    SET first_contact_at = ?3, last_contact_at = ?4, phone = ?5,
                        updated_at = MAX(updated_at, ?6)
                  WHERE org_id = ?1 AND id = ?2",
                rusqlite::params![
                    ctx.org,
                    id,
                    merged_first,
                    merged_last,
                    merged_phone,
                    ctx.now
                ],
            )
            .map_err(|error| StoreError::from_write("org_contacts", error))?;
        }
        return Ok((id, false, changed));
    }
    let id = uuid::Uuid::now_v7().to_string();
    let name = channel_display_name(
        state.address_book_name.as_deref(),
        state.business_name.as_deref(),
        state.profile_name.as_deref(),
        state.phone.as_deref(),
        &state.external_key,
    );
    let sort_key = sort_key_for(&name);
    let letter = letter_for(&sort_key);
    conn.execute(
        "INSERT INTO org_contacts
            (id, org_id, identity, phone, name, letter, sort_key,
             first_contact_at, last_contact_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        rusqlite::params![
            id,
            ctx.org,
            identity,
            state.phone,
            name,
            letter,
            sort_key,
            state.first_contact_at.unwrap_or(state.first_seen_at),
            state.last_contact_at.unwrap_or(state.last_seen_at),
            ctx.now,
            ctx.now,
        ],
    )
    .map_err(|error| StoreError::from_write("org_contacts", error))?;
    Ok((id, true, true))
}

fn insert_or_touch_origin(
    conn: &Connection,
    ctx: &ApplyContext<'_>,
    org_contact_id: &str,
    external_key: &str,
    first: i64,
    last: i64,
) -> TransitionOutcome<bool> {
    if let Some(existing) =
        find_origin_id(conn, ctx.org, org_contact_id, ctx.integration, external_key)?
    {
        return touch_origin_dates(conn, ctx.org, &existing, first, last, ctx.now);
    }
    let id = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO org_contact_origins
            (id, org_id, org_contact_id, integration_id, external_key, label, kind,
             first_contact_at, last_contact_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        rusqlite::params![
            id,
            ctx.org,
            org_contact_id,
            ctx.integration,
            external_key,
            ctx.channel.label,
            ctx.channel.kind,
            first,
            last,
        ],
    )
    .map_err(|error| StoreError::from_write("org_contact_origins", error))?;
    Ok(true)
}

pub(crate) fn refresh_org_contact(
    conn: &Connection,
    org: &str,
    contact_id: &str,
    now: i64,
) -> TransitionOutcome<bool> {
    type CurrentContact = (
        String,
        String,
        String,
        String,
        Option<String>,
        i64,
        i64,
        i64,
    );
    let current: Option<CurrentContact> = conn
        .query_row(
            "SELECT name, letter, sort_key, identity, phone, first_contact_at, last_contact_at, updated_at
               FROM org_contacts WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![org, contact_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                ))
            },
        )
        .optional()
        .map_err(StoreError::from)?;
    let Some((name, letter, sort_key, _identity, phone, first, last, _updated_at)) = current else {
        return Ok(false);
    };
    let stats: (i64, i64, i64) = conn.query_row(
        "SELECT COALESCE(MIN(o.first_contact_at), 0), COALESCE(MAX(o.last_contact_at), 0), COUNT(*)
           FROM org_contact_origins o
           LEFT JOIN integrations i ON i.org_id = o.org_id AND i.id = o.integration_id
          WHERE o.org_id = ?1 AND o.org_contact_id = ?2
            AND (o.integration_id IS NULL OR i.owner_actor_id IS NULL)",
        rusqlite::params![org, contact_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let mut statement = conn.prepare(
        "SELECT cc.address_book_name, cc.address_book_name_at, cc.business_name,
                cc.business_name_at, cc.profile_name, cc.profile_name_at, cc.phone,
                cc.external_key
           FROM org_contact_origins o
           JOIN integrations i
             ON i.org_id = o.org_id
            AND i.id = o.integration_id
            AND i.owner_actor_id IS NULL
           JOIN channel_contacts cc
             ON cc.org_id = o.org_id
            AND cc.integration_id = o.integration_id
            AND cc.external_key = o.external_key
          WHERE o.org_id = ?1 AND o.org_contact_id = ?2",
    )?;
    let rows = statement.query_map(rusqlite::params![org, contact_id], |row| {
        Ok((
            row.get::<_, Option<String>>(0)?,
            row.get::<_, Option<i64>>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<i64>>(3)?,
            row.get::<_, Option<String>>(4)?,
            row.get::<_, Option<i64>>(5)?,
            row.get::<_, Option<String>>(6)?,
            row.get::<_, String>(7)?,
        ))
    })?;
    let mut candidates = Vec::new();
    for row in rows {
        candidates.push(row?);
    }
    let mut resolved_phone = phone.clone();
    if resolved_phone.is_none() {
        resolved_phone = candidates.iter().find_map(|row| row.6.clone());
    }
    let resolved_name = if candidates.is_empty() {
        name.clone()
    } else {
        let mut saved_name: Option<String> = None;
        let mut saved_at: Option<i64> = None;
        for (candidate_name, candidate_at, _, _, _, _, _, external_key) in &candidates {
            if let Some(candidate_name) = candidate_name
                && !name_is_phone(candidate_name, resolved_phone.as_deref(), external_key)
                && saved_candidate_better(
                    &Some(candidate_name.clone()),
                    *candidate_at,
                    &saved_name,
                    saved_at,
                )
            {
                saved_name = Some(candidate_name.clone());
                saved_at = *candidate_at;
            }
        }
        if let Some(saved_name) = saved_name {
            saved_name
        } else {
            let mut business: Option<String> = None;
            let mut business_at: Option<i64> = None;
            for (_, _, candidate_name, candidate_at, _, _, _, _) in &candidates {
                if let Some(candidate_name) = candidate_name
                    && (business.is_none()
                        || timestamped_better(*candidate_at, business_at)
                        || (*candidate_at == business_at && business_at.is_none()))
                {
                    business = Some(candidate_name.clone());
                    business_at = *candidate_at;
                }
            }
            if let Some(business) = business {
                business
            } else {
                let mut profile: Option<String> = None;
                let mut profile_at: Option<i64> = None;
                for (_, _, _, _, candidate_name, candidate_at, _, _) in &candidates {
                    if let Some(candidate_name) = candidate_name
                        && (profile.is_none()
                            || timestamped_better(*candidate_at, profile_at)
                            || (*candidate_at == profile_at && profile_at.is_none()))
                    {
                        profile = Some(candidate_name.clone());
                        profile_at = *candidate_at;
                    }
                }
                if let Some(profile) = profile {
                    profile
                } else if let Some(phone) =
                    resolved_phone.as_deref().filter(|value| !value.is_empty())
                {
                    contact_names::format_phone(phone)
                } else {
                    candidates
                        .first()
                        .map(|row| row.7.clone())
                        .filter(|value| !value.is_empty())
                        .unwrap_or_else(|| name.clone())
                }
            }
        }
    };
    let new_letter = if resolved_name == name && resolved_phone == phone && stats.2 == 0 {
        letter.clone()
    } else {
        letter_for(&sort_key_for(&resolved_name))
    };
    let new_sort_key = sort_key_for(&resolved_name);
    let new_first = if stats.2 > 0 { stats.0 } else { first };
    let new_last = if stats.2 > 0 { stats.1 } else { last };
    let changed = resolved_name != name
        || new_letter != letter
        || new_sort_key != sort_key
        || resolved_phone != phone
        || new_first != first
        || new_last != last;
    if changed {
        conn.execute(
            "UPDATE org_contacts
                SET name = ?3, letter = ?4, sort_key = ?5, phone = ?6,
                    first_contact_at = ?7, last_contact_at = ?8, updated_at = MAX(updated_at, ?9)
              WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![
                org,
                contact_id,
                resolved_name,
                new_letter,
                new_sort_key,
                resolved_phone,
                new_first,
                new_last,
                now,
            ],
        )
        .map_err(|error| StoreError::from_write("org_contacts", error))?;
    }
    Ok(changed)
}

pub(crate) fn ensure_active_contact(
    conn: &Connection,
    org: &str,
    integration: &str,
    external_key: &str,
    phone: Option<&str>,
    now: i64,
) -> TransitionOutcome<Option<String>> {
    let Some(channel) = load_channel(conn, org, integration)? else {
        return Err(channel_not_found(integration));
    };
    if channel.owner_actor_id.is_some() {
        return Ok(None);
    }
    let Some(phone) = phone.and_then(normalize_phone) else {
        return Ok(None);
    };
    let trimmed_key = external_key.trim();
    let key = if trimmed_key.is_empty() {
        phone.as_str()
    } else {
        trimmed_key
    };
    let identity = format!("phone:{phone}");
    let existing: Option<(String, Option<String>)> = conn
        .query_row(
            "SELECT id, phone FROM org_contacts WHERE org_id = ?1 AND identity = ?2",
            rusqlite::params![org, identity],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(StoreError::from)?;
    let mut changed = false;
    let mut created = false;
    let contact_id = match existing {
        Some((id, stored_phone)) => {
            if stored_phone.as_deref() != Some(phone.as_str()) {
                conn.execute(
                    "UPDATE org_contacts
                        SET phone = ?3, updated_at = MAX(updated_at, ?4)
                      WHERE org_id = ?1 AND id = ?2",
                    rusqlite::params![org, id, phone, now],
                )
                .map_err(|error| StoreError::from_write("org_contacts", error))?;
                changed = true;
            }
            id
        }
        None => {
            let id = uuid::Uuid::now_v7().to_string();
            let name = contact_names::format_phone(&phone);
            let sort_key = sort_key_for(&name);
            let letter = letter_for(&sort_key);
            conn.execute(
                "INSERT INTO org_contacts
                    (id, org_id, identity, phone, name, letter, sort_key,
                     first_contact_at, last_contact_at, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?8, ?8)",
                rusqlite::params![id, org, identity, phone, name, letter, sort_key, now],
            )
            .map_err(|error| StoreError::from_write("org_contacts", error))?;
            changed = true;
            created = true;
            id
        }
    };
    if !key.is_empty() && find_origin_id(conn, org, &contact_id, integration, key)?.is_none() {
        let origin_id = uuid::Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO org_contact_origins
                (id, org_id, org_contact_id, integration_id, external_key, label, kind,
                 first_contact_at, last_contact_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
            rusqlite::params![
                origin_id,
                org,
                contact_id,
                integration,
                key,
                channel.label,
                channel.kind,
                now
            ],
        )
        .map_err(|error| StoreError::from_write("org_contact_origins", error))?;
        conn.execute(
            "UPDATE org_contacts SET updated_at = MAX(updated_at, ?3)
              WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![org, contact_id, now],
        )
        .map_err(|error| StoreError::from_write("org_contacts", error))?;
        changed = true;
    }
    if created && refresh_org_contact(conn, org, &contact_id, now)? {
        changed = true;
    }
    if changed {
        publish_contacts_changed(conn, org, integration, true)?;
    }
    Ok(Some(contact_id))
}

fn merge_org_contacts(
    conn: &Connection,
    org: &str,
    survivor: &str,
    absorbed: &str,
    now: i64,
) -> TransitionOutcome<()> {
    let mut statement = conn.prepare(
        "SELECT id, integration_id, external_key, label, kind, first_contact_at, last_contact_at
           FROM org_contact_origins WHERE org_id = ?1 AND org_contact_id = ?2",
    )?;
    let rows = statement.query_map(rusqlite::params![org, absorbed], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, Option<String>>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, i64>(5)?,
            row.get::<_, i64>(6)?,
        ))
    })?;
    let mut origins = Vec::new();
    for row in rows {
        origins.push(row?);
    }
    drop(statement);
    for (id, integration, external_key, label, kind, first, last) in origins {
        if let Some(integration) = integration.as_deref() {
            let existing = find_origin_id(conn, org, survivor, integration, &external_key)?;
            if let Some(existing) = existing {
                conn.execute(
                    "UPDATE org_contact_origins
                        SET first_contact_at = MIN(first_contact_at, ?3),
                            last_contact_at = MAX(last_contact_at, ?4)
                      WHERE org_id = ?1 AND id = ?2",
                    rusqlite::params![org, existing, first, last],
                )?;
                conn.execute(
                    "DELETE FROM org_contact_origins WHERE org_id = ?1 AND id = ?2",
                    rusqlite::params![org, id],
                )?;
                continue;
            }
        }
        let _ = (label, kind);
        conn.execute(
            "UPDATE org_contact_origins SET org_contact_id = ?3 WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![org, id, survivor],
        )?;
    }
    let survivor_row: Option<(Option<String>, i64, i64, i64, String, String)> = conn
        .query_row(
            "SELECT phone, first_contact_at, last_contact_at, created_at, name, identity
               FROM org_contacts WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![org, survivor],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )
        .optional()
        .map_err(StoreError::from)?;
    let absorbed_row: Option<(Option<String>, i64, i64, i64, String, String)> = conn
        .query_row(
            "SELECT phone, first_contact_at, last_contact_at, created_at, name, identity
               FROM org_contacts WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![org, absorbed],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )
        .optional()
        .map_err(StoreError::from)?;
    if let Some((phone, first, last, created, name, identity)) = survivor_row {
        let absorbed_view =
            absorbed_row.unwrap_or((None, first, last, created, name.clone(), identity.clone()));
        let merged_phone = phone.or(absorbed_view.0);
        let merged_first = first.min(absorbed_view.1);
        let merged_last = last.max(absorbed_view.2);
        let merged_created = created.min(absorbed_view.3);
        let survivor_is_phone = merged_phone
            .as_deref()
            .is_none_or(|phone| name_is_phone(&name, Some(phone), &identity));
        let merged_name = if survivor_is_phone && !absorbed_view.4.is_empty() {
            absorbed_view.4
        } else {
            name
        };
        let sort_key = sort_key_for(&merged_name);
        let letter = letter_for(&sort_key);
        conn.execute(
            "UPDATE org_contacts
                SET phone = ?3, name = ?4, letter = ?5, sort_key = ?6,
                    first_contact_at = ?7, last_contact_at = ?8, created_at = ?9,
                    updated_at = MAX(updated_at, ?10)
              WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![
                org,
                survivor,
                merged_phone,
                merged_name,
                letter,
                sort_key,
                merged_first,
                merged_last,
                merged_created,
                now,
            ],
        )
        .map_err(|error| StoreError::from_write("org_contacts", error))?;
    }
    conn.execute(
        "DELETE FROM org_contacts WHERE org_id = ?1 AND id = ?2",
        rusqlite::params![org, absorbed],
    )?;
    refresh_org_contact(conn, org, survivor, now)?;
    Ok(())
}

fn reconcile_org_identity(
    conn: &Connection,
    ctx: &ApplyContext<'_>,
    contact_id: &str,
    state: &ChannelState,
) -> TransitionOutcome<(String, bool)> {
    let current: Option<(String, Option<String>, i64)> = conn
        .query_row(
            "SELECT identity, phone, updated_at FROM org_contacts WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![ctx.org, contact_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(StoreError::from)?;
    let Some((identity, phone, updated_at)) = current else {
        return Ok((contact_id.to_owned(), false));
    };
    let desired = match state.phone.as_deref() {
        Some(phone) => format!("phone:{phone}"),
        None if identity.starts_with("phone:") => identity.clone(),
        None => format!("channel:{}:{}", ctx.integration, state.external_key),
    };
    if desired == identity {
        if state.phone.is_some() && phone != state.phone {
            conn.execute(
                "UPDATE org_contacts SET phone = ?3, updated_at = MAX(updated_at, ?4)
                  WHERE org_id = ?1 AND id = ?2",
                rusqlite::params![ctx.org, contact_id, state.phone, ctx.now],
            )?;
            return Ok((contact_id.to_owned(), true));
        }
        let _ = updated_at;
        return Ok((contact_id.to_owned(), false));
    }
    if let Some(other) = find_org_contact_by_identity(conn, ctx.org, &desired, Some(contact_id))? {
        merge_org_contacts(conn, ctx.org, &other, contact_id, ctx.now)?;
        if let Some(phone) = state.phone.as_deref() {
            conn.execute(
                "UPDATE org_contacts
                    SET phone = COALESCE(phone, ?3), updated_at = MAX(updated_at, ?4)
                  WHERE org_id = ?1 AND id = ?2",
                rusqlite::params![ctx.org, other, phone, ctx.now],
            )?;
        }
        return Ok((other, true));
    }
    conn.execute(
        "UPDATE org_contacts
            SET identity = ?3, phone = COALESCE(?4, phone), updated_at = MAX(updated_at, ?5)
          WHERE org_id = ?1 AND id = ?2",
        rusqlite::params![ctx.org, contact_id, desired, state.phone, ctx.now],
    )
    .map_err(|error| StoreError::from_write("org_contacts", error))?;
    Ok((contact_id.to_owned(), true))
}

fn sync_org_for_channel(
    conn: &Connection,
    ctx: &ApplyContext<'_>,
    old_keys: &[String],
    state: &ChannelState,
    allow_org_create: bool,
) -> TransitionOutcome<bool> {
    if ctx.channel.owner_actor_id.is_some() {
        return Ok(false);
    }
    let mut org_changed = false;
    let mut affected: BTreeSet<String> = BTreeSet::new();
    let canonical = state.external_key.as_str();
    for old_key in old_keys {
        if old_key == canonical {
            continue;
        }
        let origins = load_origins_for_key(conn, ctx.org, ctx.integration, old_key)?;
        for origin in origins {
            if let Some(existing) = find_origin_id(
                conn,
                ctx.org,
                &origin.org_contact_id,
                ctx.integration,
                canonical,
            )? {
                if existing != origin.id {
                    conn.execute(
                        "UPDATE org_contact_origins
                            SET first_contact_at = MIN(first_contact_at, ?3),
                                last_contact_at = MAX(last_contact_at, ?4)
                          WHERE org_id = ?1 AND id = ?2",
                        rusqlite::params![
                            ctx.org,
                            existing,
                            origin.first_contact_at,
                            origin.last_contact_at
                        ],
                    )?;
                    conn.execute(
                        "DELETE FROM org_contact_origins WHERE org_id = ?1 AND id = ?2",
                        rusqlite::params![ctx.org, origin.id],
                    )?;
                }
            } else {
                conn.execute(
                    "UPDATE org_contact_origins SET external_key = ?4
                      WHERE org_id = ?1 AND id = ?2 AND integration_id = ?3",
                    rusqlite::params![ctx.org, origin.id, ctx.integration, canonical],
                )
                .map_err(|error| StoreError::from_write("org_contact_origins", error))?;
            }
            affected.insert(origin.org_contact_id);
            org_changed = true;
        }
    }
    let current = load_origins_for_key(conn, ctx.org, ctx.integration, canonical)?;
    if current.is_empty() {
        if allow_org_create {
            let (org_contact_id, _created, _changed) =
                create_or_touch_org_contact(conn, ctx, state)?;
            insert_or_touch_origin(
                conn,
                ctx,
                &org_contact_id,
                canonical,
                state.first_contact_at.unwrap_or(state.first_seen_at),
                state.last_contact_at.unwrap_or(state.last_seen_at),
            )?;
            affected.insert(org_contact_id);
            org_changed = true;
        }
    } else {
        for origin in current {
            let first = state
                .first_contact_at
                .map_or(origin.first_contact_at, |value| {
                    origin.first_contact_at.min(value)
                });
            let last = state
                .last_contact_at
                .map_or(origin.last_contact_at, |value| {
                    origin.last_contact_at.max(value)
                });
            if first != origin.first_contact_at
                || last != origin.last_contact_at
                || origin.label != ctx.channel.label
                || origin.kind != ctx.channel.kind
            {
                conn.execute(
                    "UPDATE org_contact_origins
                        SET first_contact_at = ?3, last_contact_at = ?4, label = ?5, kind = ?6
                      WHERE org_id = ?1 AND id = ?2",
                    rusqlite::params![
                        ctx.org,
                        origin.id,
                        first,
                        last,
                        ctx.channel.label,
                        ctx.channel.kind
                    ],
                )
                .map_err(|error| StoreError::from_write("org_contact_origins", error))?;
                org_changed = true;
            }
            affected.insert(origin.org_contact_id);
        }
    }
    let mut survivors = BTreeSet::new();
    for contact_id in affected {
        let (survivor, changed) = reconcile_org_identity(conn, ctx, &contact_id, state)?;
        if changed {
            org_changed = true;
        }
        survivors.insert(survivor);
    }
    for survivor in survivors {
        if refresh_org_contact(conn, ctx.org, &survivor, ctx.now)? {
            org_changed = true;
        }
    }
    Ok(org_changed)
}

#[allow(clippy::too_many_arguments)]
fn apply_fields(
    state: &mut ChannelState,
    observed_at: i64,
    saved: &AddressBookName,
    business: Option<String>,
    profile: Option<String>,
    details: Option<String>,
    line_phone: Option<String>,
    phone: Option<String>,
    alias: Option<String>,
    input_key: &str,
    source: ObservationSource,
) {
    if let Some(phone) = phone {
        state.phone = Some(phone);
    }
    if state.alias.is_none()
        && let Some(alias) = alias
    {
        state.alias = Some(alias);
    }
    if source == ObservationSource::AddressBookEvent {
        match saved {
            AddressBookName::Keep => {}
            AddressBookName::Clear => {
                if saved_candidate_better(
                    &None,
                    Some(observed_at),
                    &state.address_book_name,
                    state.address_book_name_at,
                ) {
                    state.address_book_name = None;
                    state.address_book_name_at = Some(observed_at);
                }
            }
            AddressBookName::Set(name) => {
                let clean = clean_name(name);
                let candidate = match clean {
                    Some(name) if name_is_phone(&name, state.phone.as_deref(), input_key) => None,
                    other => other,
                };
                if saved_candidate_better(
                    &candidate,
                    Some(observed_at),
                    &state.address_book_name,
                    state.address_book_name_at,
                ) {
                    state.address_book_name = candidate;
                    state.address_book_name_at = Some(observed_at);
                }
            }
        }
    }
    if let Some(business) = business
        && state.business_name_at.is_none_or(|at| observed_at >= at)
    {
        state.business_name = Some(business);
        state.business_name_at = Some(observed_at);
    }
    if let Some(profile) = profile
        && state.profile_name_at.is_none_or(|at| observed_at >= at)
    {
        state.profile_name = Some(profile);
        state.profile_name_at = Some(observed_at);
    }
    if let Some(details) = details
        && state.details_at.is_none_or(|at| observed_at >= at)
    {
        state.details_json = details;
        state.details_at = Some(observed_at);
    }
    if let Some(line_phone) = line_phone
        && state.line_phone_at.is_none_or(|at| observed_at >= at)
    {
        state.line_phone = Some(line_phone);
        state.line_phone_at = Some(observed_at);
    }
    state.first_seen_at = state.first_seen_at.min(observed_at);
    state.last_seen_at = state.last_seen_at.max(observed_at);
    if source == ObservationSource::Message {
        state.first_contact_at =
            merge_contact_date(state.first_contact_at, Some(observed_at), true);
        state.last_contact_at = merge_contact_date(state.last_contact_at, Some(observed_at), false);
    }
}

fn normalize_observation(
    observation: &ContactObservation,
    phone: Option<String>,
) -> (
    AddressBookName,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
) {
    let saved = match &observation.address_book_name {
        AddressBookName::Keep => AddressBookName::Keep,
        AddressBookName::Clear => AddressBookName::Clear,
        AddressBookName::Set(name) => match clean_name(name) {
            Some(clean) => AddressBookName::Set(clean),
            None => AddressBookName::Keep,
        },
    };
    let business = observation.business_name.as_deref().and_then(clean_name);
    let profile = observation.profile_name.as_deref().and_then(clean_name);
    let details = observation.details.as_ref().and_then(sanitize_details);
    let line_phone = observation.line_phone.as_deref().and_then(normalize_phone);
    let _ = phone;
    (saved, business, profile, details, line_phone)
}

fn apply_one(
    conn: &Connection,
    ctx: &ApplyContext<'_>,
    observation: &ContactObservation,
) -> TransitionOutcome<ApplyOne> {
    let Some(input_key) = normalize_key(&observation.external_key) else {
        return Ok(ApplyOne::default());
    };
    if is_excluded_external_key(&input_key) {
        return Ok(ApplyOne::default());
    }
    let mut phone = observation.phone.as_deref().and_then(normalize_phone);
    if phone.is_none() && !input_key.is_empty() && input_key.chars().all(|c| c.is_ascii_digit()) {
        phone = Some(input_key.clone());
    }
    let alias = observation
        .alias
        .as_deref()
        .and_then(normalize_key)
        .filter(|value| !is_excluded_external_key(value));
    let mut keys = BTreeSet::new();
    keys.insert(input_key.clone());
    if let Some(phone) = &phone {
        keys.insert(phone.clone());
    }
    if let Some(alias) = &alias {
        keys.insert(alias.clone());
    }
    let existing = load_matching_channels(conn, ctx.org, ctx.integration, &keys)?;
    let observed_at = observation.observed_at;
    if !existing.is_empty()
        && let Some(incoming) = phone.as_deref()
    {
        let latest = existing
            .iter()
            .map(|state| state.last_seen_at)
            .max()
            .unwrap_or(i64::MIN);
        if let Some(existing_phone) = existing.iter().find_map(|state| state.phone.as_deref())
            && incoming != existing_phone
            && observed_at < latest
        {
            phone = None;
        }
    }
    let (saved, business, profile, details, line_phone) =
        normalize_observation(observation, phone.clone());
    let allow_org_create =
        observation.source == ObservationSource::Message && ctx.channel.owner_actor_id.is_none();
    let created = existing.is_empty();
    let old_keys: Vec<String> = existing
        .iter()
        .map(|state| state.external_key.clone())
        .collect();
    let (mut state, merged_count, before) = if created {
        let canonical = phone.clone().unwrap_or_else(|| input_key.clone());
        let mut alias_value = alias.clone();
        if alias_value.as_deref() == Some(canonical.as_str()) || alias_value == phone {
            alias_value = None;
        }
        if alias_value.is_none() && input_key != canonical && Some(&input_key) != phone.as_ref() {
            alias_value = Some(input_key.clone());
        }
        let mut state = ChannelState {
            id: uuid::Uuid::now_v7().to_string(),
            external_key: canonical,
            line_phone: None,
            line_phone_at: None,
            phone: None,
            alias: alias_value,
            address_book_name: None,
            address_book_name_at: None,
            business_name: None,
            business_name_at: None,
            profile_name: None,
            profile_name_at: None,
            display_name: String::new(),
            letter: String::new(),
            sort_key: String::new(),
            details_json: "{}".to_owned(),
            details_at: None,
            first_seen_at: observed_at,
            last_seen_at: observed_at,
            created_at: ctx.now,
            updated_at: ctx.now,
            first_contact_at: None,
            last_contact_at: None,
        };
        apply_fields(
            &mut state,
            observed_at,
            &saved,
            business,
            profile,
            details,
            line_phone,
            phone.clone(),
            alias.clone(),
            &input_key,
            observation.source,
        );
        if state.alias.as_deref() == Some(state.external_key.as_str()) {
            state.alias = None;
        }
        finish_state(&mut state);
        (state, 0usize, None)
    } else {
        let target_phone = phone
            .clone()
            .or_else(|| existing.iter().find_map(|state| state.phone.clone()));
        let canonical = target_phone.clone().unwrap_or_else(|| input_key.clone());
        let survivor_index = existing
            .iter()
            .position(|state| state.external_key == canonical)
            .or_else(|| existing.iter().position(|state| state.phone.is_some()))
            .unwrap_or(0);
        let before = existing[survivor_index].clone();
        let mut state = before.clone();
        for (index, other) in existing.iter().enumerate() {
            if index == survivor_index {
                continue;
            }
            merge_states(&mut state, other);
            if state.alias.is_none()
                && other.external_key != canonical
                && Some(&other.external_key) != state.phone.as_ref()
            {
                state.alias = Some(other.external_key.clone());
            }
        }
        state.external_key = canonical;
        allow_alias_after_canonical(&mut state, &input_key, &phone, &alias);
        apply_fields(
            &mut state,
            observed_at,
            &saved,
            business,
            profile,
            details,
            line_phone,
            phone.clone(),
            alias.clone(),
            &input_key,
            observation.source,
        );
        if state.alias.as_deref() == Some(state.external_key.as_str()) {
            state.alias = None;
        }
        finish_state(&mut state);
        (state, existing.len().saturating_sub(1), Some(before))
    };
    let changed = match &before {
        None => true,
        Some(before) => !state.same_content(before) || merged_count > 0,
    };
    if let Some(before) = &before {
        if changed {
            state.updated_at = before.updated_at.max(ctx.now);
        } else {
            state.updated_at = before.updated_at;
        }
    }
    if created {
        insert_channel_state(conn, ctx, &state)?;
    } else {
        let survivor_id = before
            .as_ref()
            .map(|before| before.id.clone())
            .unwrap_or_default();
        for other in &existing {
            if other.id != survivor_id {
                conn.execute(
                    "DELETE FROM channel_contacts WHERE org_id = ?1 AND integration_id = ?2 AND id = ?3",
                    rusqlite::params![ctx.org, ctx.integration, other.id],
                )
                .map_err(|error| StoreError::from_write("channel_contacts", error))?;
            }
        }
        if changed {
            update_channel_state(conn, ctx, &state)?;
        }
    }
    let org_changed = sync_org_for_channel(conn, ctx, &old_keys, &state, allow_org_create)?;
    Ok(ApplyOne {
        changed,
        created,
        updated: !created && changed,
        merged: merged_count,
        org_changed,
    })
}

fn allow_alias_after_canonical(
    state: &mut ChannelState,
    input_key: &str,
    phone: &Option<String>,
    alias: &Option<String>,
) {
    if state.alias.is_none() {
        if let Some(alias) = alias
            && alias == input_key
            && input_key != state.external_key
            && Some(alias) != phone.as_ref()
        {
            state.alias = Some(alias.clone());
        }
        if state.alias.is_none()
            && input_key != state.external_key
            && Some(&input_key.to_owned()) != phone.as_ref()
        {
            state.alias = Some(input_key.to_owned());
        }
    }
    if state.alias.as_deref() == Some(state.external_key.as_str()) || state.alias == *phone {
        state.alias = None;
    }
}

fn ensure_sync_row(
    conn: &Connection,
    org: &str,
    integration: &str,
    now: i64,
) -> TransitionOutcome<()> {
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM integrations WHERE org_id = ?1 AND id = ?2)",
        rusqlite::params![org, integration],
        |row| row.get(0),
    )?;
    if !exists {
        return Err(channel_not_found(integration));
    }
    conn.execute(
        "INSERT INTO channel_contact_sync
            (org_id, integration_id, state, paused, total, hidden, created_at, updated_at)
         VALUES (?1, ?2, 'never', 0, 0, 0, ?3, ?3)
         ON CONFLICT(org_id, integration_id) DO NOTHING",
        rusqlite::params![org, integration, now],
    )
    .map_err(|error| StoreError::from_write("channel_contact_sync", error))?;
    Ok(())
}

fn database_now_ms(conn: &Connection) -> TransitionOutcome<i64> {
    conn.query_row(
        "SELECT CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER)",
        [],
        |row| row.get(0),
    )
    .map_err(StoreError::from)
}

fn publish_contacts_changed(
    conn: &Connection,
    org: &str,
    integration: &str,
    org_scope: bool,
) -> TransitionOutcome<bool> {
    let published_at = database_now_ms(conn)?;
    ensure_sync_row(conn, org, integration, published_at)?;
    let last: Option<i64> = conn
        .query_row(
            "SELECT last_event_at FROM channel_contact_sync
              WHERE org_id = ?1 AND integration_id = ?2",
            rusqlite::params![org, integration],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?
        .flatten();
    if let Some(last) = last
        && (published_at - last).abs() < EVENT_WINDOW_MS
    {
        return Ok(false);
    }
    conn.execute(
        "UPDATE channel_contact_sync
            SET last_event_at = ?3, updated_at = MAX(updated_at, ?3)
          WHERE org_id = ?1 AND integration_id = ?2",
        rusqlite::params![org, integration, published_at],
    )?;
    let payload = if org_scope {
        json!({ "scope": "org", "integration_id": Value::Null })
    } else {
        json!({ "scope": "channel", "integration_id": integration })
    };
    write_org_event(
        conn,
        org,
        None,
        EVENT_CONTACTS_CHANGED,
        &payload.to_string(),
        published_at,
    )?;
    Ok(true)
}

fn apply_batch(
    conn: &Connection,
    org: &str,
    integration: &str,
    observations: &[ContactObservation],
    now: i64,
) -> TransitionOutcome<ContactBatchReport> {
    let Some(channel) = load_channel(conn, org, integration)? else {
        return Err(channel_not_found(integration));
    };
    let ctx = ApplyContext {
        org,
        integration,
        channel: &channel,
        now,
    };
    let mut report = ContactBatchReport::default();
    let mut channel_changed = false;
    let mut org_changed = false;
    for observation in observations {
        let outcome = apply_one(conn, &ctx, observation)?;
        report.processed += 1;
        report.created += usize::from(outcome.created);
        report.updated += usize::from(outcome.updated);
        report.merged += outcome.merged;
        if outcome.changed || outcome.created {
            channel_changed = true;
        }
        if outcome.org_changed {
            org_changed = true;
        }
    }
    report.org_changed = org_changed;
    if channel_changed || org_changed {
        publish_contacts_changed(conn, org, integration, org_changed)?;
    }
    Ok(report)
}

pub fn record_inbound(
    conn: &Connection,
    inbound: InboundContact<'_>,
) -> TransitionOutcome<ContactBatchReport> {
    let text_org = inbound.org_id.to_string();
    let text_integration = inbound.integration_id.to_string();
    let observation = ContactObservation {
        external_key: inbound.external_key.to_owned(),
        phone: inbound.phone.map(str::to_owned),
        alias: inbound.alias.map(str::to_owned),
        address_book_name: AddressBookName::Keep,
        business_name: None,
        profile_name: inbound.profile_name.map(str::to_owned),
        details: None,
        source: ObservationSource::Message,
        line_phone: inbound.line_phone.map(str::to_owned),
        observed_at: inbound.observed_at,
    };
    apply_batch(
        conn,
        &text_org,
        &text_integration,
        &[observation],
        inbound.observed_at,
    )
}

pub(crate) fn clear_contact_list_for_owner_change(
    conn: &Connection,
    org: &str,
    integration: &str,
    now: i64,
) -> TransitionOutcome<()> {
    conn.execute(
        "DELETE FROM channel_contacts WHERE org_id = ?1 AND integration_id = ?2",
        rusqlite::params![org, integration],
    )
    .map_err(|error| StoreError::from_write("channel_contacts", error))?;
    let affected: Vec<String> = {
        let mut statement = conn.prepare(
            "SELECT DISTINCT org_contact_id FROM org_contact_origins
              WHERE org_id = ?1 AND integration_id = ?2",
        )?;
        let rows = statement.query_map(rusqlite::params![org, integration], |row| row.get(0))?;
        let mut collected = Vec::new();
        for row in rows {
            collected.push(row?);
        }
        collected
    };
    conn.execute(
        "DELETE FROM org_contact_origins WHERE org_id = ?1 AND integration_id = ?2",
        rusqlite::params![org, integration],
    )
    .map_err(|error| StoreError::from_write("org_contact_origins", error))?;
    for contact_id in affected {
        refresh_org_contact(conn, org, &contact_id, now)?;
    }
    ensure_sync_row(conn, org, integration, now)?;
    conn.execute(
        "UPDATE channel_contact_sync
            SET paused = 1, state = 'never', error_code = NULL, lease_until = NULL,
                lease_owner = NULL, requested_at = NULL, total = 0, hidden = 0,
                updated_at = ?3
          WHERE org_id = ?1 AND integration_id = ?2",
        rusqlite::params![org, integration, now],
    )
    .map_err(|error| StoreError::from_write("channel_contact_sync", error))?;
    Ok(())
}

fn reservation_valid(
    conn: &Connection,
    org: &str,
    integration: &str,
    reservation: &SyncReservation,
    now: i64,
) -> TransitionOutcome<bool> {
    let row: Option<(i64, Option<String>, Option<i64>)> = conn
        .query_row(
            "SELECT paused, lease_owner, lease_until FROM channel_contact_sync
              WHERE org_id = ?1 AND integration_id = ?2",
            rusqlite::params![org, integration],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(StoreError::from)?;
    Ok(matches!(
        row,
        Some((paused, Some(owner), Some(until)))
            if paused == 0
                && owner == reservation.token
                && until == reservation.lease_until
                && until > now
    ))
}

fn apply_connected_line_in(
    conn: &Connection,
    org: &str,
    integration: &str,
    connected: &str,
    now: i64,
) -> TransitionOutcome<LineChangeReport> {
    let rows: Vec<(String, Option<String>)> = {
        let mut statement = conn.prepare(
            "SELECT id, line_phone FROM channel_contacts
              WHERE org_id = ?1 AND integration_id = ?2
              ORDER BY id",
        )?;
        let rows = statement.query_map(rusqlite::params![org, integration], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
        let mut collected = Vec::new();
        for row in rows {
            collected.push(row?);
        }
        collected
    };
    let mut deleted = 0usize;
    let mut filled = 0usize;
    for (id, line_phone) in rows {
        match line_phone {
            Some(current) if current != connected => {
                conn.execute(
                    "DELETE FROM channel_contacts
                      WHERE org_id = ?1 AND integration_id = ?2 AND id = ?3",
                    rusqlite::params![org, integration, id],
                )
                .map_err(|error| StoreError::from_write("channel_contacts", error))?;
                deleted += 1;
            }
            None => {
                conn.execute(
                    "UPDATE channel_contacts
                        SET line_phone = ?4, line_phone_at = MAX(COALESCE(line_phone_at, ?5), ?5)
                      WHERE org_id = ?1 AND integration_id = ?2 AND id = ?3",
                    rusqlite::params![org, integration, id, connected, now],
                )
                .map_err(|error| StoreError::from_write("channel_contacts", error))?;
                filled += 1;
            }
            Some(_) => {}
        }
    }
    if deleted > 0 {
        ensure_sync_row(conn, org, integration, now)?;
        conn.execute(
            "UPDATE channel_contact_sync
                SET ignore_before = CASE
                        WHEN ignore_before IS NULL OR ignore_before < ?3 THEN ?3
                        ELSE ignore_before
                    END,
                    updated_at = ?3
              WHERE org_id = ?1 AND integration_id = ?2",
            rusqlite::params![org, integration, now],
        )?;
    }
    let cut: Option<i64> = conn
        .query_row(
            "SELECT ignore_before FROM channel_contact_sync
              WHERE org_id = ?1 AND integration_id = ?2",
            rusqlite::params![org, integration],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?
        .flatten();
    Ok(LineChangeReport {
        deleted,
        filled,
        ignore_before: cut,
    })
}

pub struct Contacts<'a>(pub(crate) &'a Store);

impl Store {
    pub fn contacts(&self) -> Contacts<'_> {
        Contacts(self)
    }
}

impl Contacts<'_> {
    pub fn apply_observations(
        &self,
        org: OrgId,
        integration: IntegrationId,
        observations: &[ContactObservation],
    ) -> TransitionOutcome<ContactBatchReport> {
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        let observations = observations.to_vec();
        let now = self.0.now();
        self.0.write(move |conn| {
            if load_channel(conn, &text_org, &text_integration)?.is_none() {
                return Err(channel_not_found(&text_integration));
            }
            let paused: Option<i64> = conn
                .query_row(
                    "SELECT paused FROM channel_contact_sync
                      WHERE org_id = ?1 AND integration_id = ?2",
                    rusqlite::params![text_org, text_integration],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?
                .flatten();
            if paused == Some(1) {
                return Ok(ContactBatchReport::default());
            }
            apply_batch(conn, &text_org, &text_integration, &observations, now)
        })
    }

    pub fn apply_sync_batch(
        &self,
        org: OrgId,
        integration: IntegrationId,
        reservation: &SyncReservation,
        observations: &[ContactObservation],
    ) -> TransitionOutcome<ContactBatchReport> {
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        let reservation = reservation.clone();
        let observations = observations.to_vec();
        let now = self.0.now();
        self.0.write(move |conn| {
            if !reservation_valid(conn, &text_org, &text_integration, &reservation, now)? {
                return Err(StoreError::Domain(DomainError::Conflict {
                    entity: "channel_contact_sync",
                    id: text_integration.clone(),
                    reason: "the sync reservation is no longer valid".to_owned(),
                }));
            }
            apply_batch(conn, &text_org, &text_integration, &observations, now)
        })
    }

    pub fn list(
        &self,
        org: OrgId,
        access: &ContactAccess,
        filter: &ContactListFilter,
    ) -> TransitionOutcome<ContactList> {
        let text_org = org.to_string();
        let access = access.clone();
        let filter = filter.clone();
        self.0.read(move |conn| match filter.integration_id {
            Some(integration) => {
                channel_list(conn, &text_org, &access, &filter, &integration.to_string())
            }
            None => org_list(conn, &text_org, &access, &filter),
        })
    }

    pub fn profile_details_at(
        &self,
        org: OrgId,
        integration: IntegrationId,
        external_key: &str,
        phone: Option<&str>,
    ) -> TransitionOutcome<Option<i64>> {
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        let external_key = external_key.to_owned();
        let phone = phone.map(str::to_owned);
        self.0.read(move |conn| {
            conn.query_row(
                "SELECT details_at FROM channel_contacts
                  WHERE org_id = ?1 AND integration_id = ?2
                    AND (external_key = ?3 OR phone = ?3
                         OR (?4 IS NOT NULL AND (external_key = ?4 OR phone = ?4 OR alias = ?4)))
                  ORDER BY CASE WHEN external_key = ?3 OR phone = ?3 THEN 0 ELSE 1 END,
                           updated_at DESC, id
                  LIMIT 1",
                rusqlite::params![text_org, text_integration, external_key, phone],
                |row| row.get::<_, Option<i64>>(0),
            )
            .optional()
            .map_err(StoreError::from)
            .map(Option::flatten)
        })
    }

    pub fn sync_state(
        &self,
        org: OrgId,
        integration: IntegrationId,
    ) -> TransitionOutcome<ContactSyncState> {
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        self.0.read(move |conn| {
            type SyncRow = (
                String,
                i64,
                Option<i64>,
                Option<i64>,
                i64,
                i64,
                Option<String>,
                Option<i64>,
                Option<i64>,
            );
            let row: Option<SyncRow> = conn
                .query_row(
                    "SELECT state, paused, ignore_before, last_completed_at, total, hidden,
                            error_code, requested_at, lease_until
                       FROM channel_contact_sync
                      WHERE org_id = ?1 AND integration_id = ?2",
                    rusqlite::params![text_org, text_integration],
                    |row| {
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
                        ))
                    },
                )
                .optional()
                .map_err(StoreError::from)?;
            Ok(match row {
                None => ContactSyncState {
                    state: "never".to_owned(),
                    paused: false,
                    ignore_before: None,
                    last_completed_at: None,
                    total: 0,
                    hidden: 0,
                    error_code: None,
                    requested_at: None,
                    lease_until: None,
                },
                Some((
                    state,
                    paused,
                    ignore_before,
                    last_completed_at,
                    total,
                    hidden,
                    error_code,
                    requested_at,
                    lease_until,
                )) => {
                    let paused = paused != 0;
                    ContactSyncState {
                        state: if paused { "paused".to_owned() } else { state },
                        paused,
                        ignore_before,
                        last_completed_at,
                        total: u64::try_from(total).unwrap_or(0),
                        hidden: u64::try_from(hidden).unwrap_or(0),
                        error_code,
                        requested_at,
                        lease_until,
                    }
                }
            })
        })
    }

    pub fn request_sync(
        &self,
        org: OrgId,
        integration: IntegrationId,
        now: i64,
    ) -> TransitionOutcome<()> {
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        self.0.write(move |conn| {
            if load_channel(conn, &text_org, &text_integration)?.is_none() {
                return Err(channel_not_found(&text_integration));
            }
            ensure_sync_row(conn, &text_org, &text_integration, now)?;
            conn.execute(
                "UPDATE channel_contact_sync
                    SET requested_at = ?3, updated_at = ?3
                  WHERE org_id = ?1 AND integration_id = ?2",
                rusqlite::params![text_org, text_integration, now],
            )?;
            Ok(())
        })
    }

    pub fn reserve_sync(
        &self,
        org: OrgId,
        integration: IntegrationId,
        now: i64,
        lease_ms: i64,
    ) -> TransitionOutcome<Option<SyncReservation>> {
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        let lease_until = now.saturating_add(lease_ms.max(1));
        self.0.write(move |conn| {
            if load_channel(conn, &text_org, &text_integration)?.is_none() {
                return Err(channel_not_found(&text_integration));
            }
            ensure_sync_row(conn, &text_org, &text_integration, now)?;
            let row: (i64, Option<i64>, Option<i64>) = conn.query_row(
                "SELECT paused, requested_at, lease_until FROM channel_contact_sync
                  WHERE org_id = ?1 AND integration_id = ?2",
                rusqlite::params![text_org, text_integration],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?;
            let (paused, requested_at, current_lease) = row;
            if paused != 0 && requested_at.is_none() {
                return Ok(None);
            }
            if current_lease.is_some_and(|lease| lease > now) {
                return Ok(None);
            }
            let token = uuid::Uuid::now_v7().to_string();
            conn.execute(
                "UPDATE channel_contact_sync
                    SET state = 'syncing', lease_until = ?3, lease_owner = ?5,
                        last_sync_at = ?4, error_code = NULL,
                        paused = CASE WHEN requested_at IS NOT NULL THEN 0 ELSE paused END,
                        requested_at = NULL, updated_at = ?4
                  WHERE org_id = ?1 AND integration_id = ?2",
                rusqlite::params![text_org, text_integration, lease_until, now, token],
            )?;
            Ok(Some(SyncReservation { token, lease_until }))
        })
    }

    pub fn finish_sync(
        &self,
        org: OrgId,
        integration: IntegrationId,
        reservation: &SyncReservation,
        completion: SyncCompletion<'_>,
        now: i64,
    ) -> TransitionOutcome<()> {
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        let reservation = reservation.clone();
        let state = if completion.ok { "ok" } else { "error" };
        let error_code = if completion.ok {
            None
        } else {
            completion.error_code.map(str::to_owned)
        };
        self.0.write(move |conn| {
            if load_channel(conn, &text_org, &text_integration)?.is_none() {
                return Err(channel_not_found(&text_integration));
            }
            ensure_sync_row(conn, &text_org, &text_integration, now)?;
            conn.execute(
                "UPDATE channel_contact_sync
                    SET state = ?3, error_code = ?4, total = ?5, hidden = ?6,
                        lease_until = NULL, lease_owner = NULL, updated_at = ?7,
                        last_completed_at = CASE WHEN ?3 = 'ok' THEN ?7 ELSE last_completed_at END
                  WHERE org_id = ?1 AND integration_id = ?2
                    AND lease_owner = ?8 AND lease_until = ?9 AND lease_until > ?7",
                rusqlite::params![
                    text_org,
                    text_integration,
                    state,
                    error_code,
                    i64::from(completion.total),
                    i64::from(completion.hidden),
                    now,
                    reservation.token,
                    reservation.lease_until,
                ],
            )?;
            Ok(())
        })
    }

    pub fn set_paused(
        &self,
        org: OrgId,
        integration: IntegrationId,
        paused: bool,
        now: i64,
    ) -> TransitionOutcome<()> {
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        self.0.write(move |conn| {
            ensure_sync_row(conn, &text_org, &text_integration, now)?;
            if paused {
                conn.execute(
                    "UPDATE channel_contact_sync
                        SET paused = 1, requested_at = NULL, lease_until = NULL,
                            lease_owner = NULL, updated_at = ?3
                      WHERE org_id = ?1 AND integration_id = ?2",
                    rusqlite::params![text_org, text_integration, now],
                )?;
            } else {
                conn.execute(
                    "UPDATE channel_contact_sync SET paused = 0, updated_at = ?3
                      WHERE org_id = ?1 AND integration_id = ?2",
                    rusqlite::params![text_org, text_integration, now],
                )?;
            }
            Ok(())
        })
    }

    pub fn set_ignore_before(
        &self,
        org: OrgId,
        integration: IntegrationId,
        cut: i64,
        now: i64,
    ) -> TransitionOutcome<()> {
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        self.0.write(move |conn| {
            ensure_sync_row(conn, &text_org, &text_integration, now)?;
            conn.execute(
                "UPDATE channel_contact_sync
                    SET ignore_before = CASE
                            WHEN ignore_before IS NULL OR ignore_before < ?3 THEN ?3
                            ELSE ignore_before
                        END,
                        updated_at = ?4
                  WHERE org_id = ?1 AND integration_id = ?2",
                rusqlite::params![text_org, text_integration, cut, now],
            )?;
            Ok(())
        })
    }

    pub fn apply_connected_line(
        &self,
        org: OrgId,
        integration: IntegrationId,
        connected_line: Option<&str>,
        now: i64,
    ) -> TransitionOutcome<LineChangeReport> {
        let Some(connected) = connected_line.and_then(normalize_phone) else {
            return Ok(LineChangeReport::default());
        };
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        self.0.write(move |conn| {
            if load_channel(conn, &text_org, &text_integration)?.is_none() {
                return Err(channel_not_found(&text_integration));
            }
            let paused: Option<i64> = conn
                .query_row(
                    "SELECT paused FROM channel_contact_sync
                      WHERE org_id = ?1 AND integration_id = ?2",
                    rusqlite::params![text_org, text_integration],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?
                .flatten();
            if paused == Some(1) {
                return Ok(LineChangeReport::default());
            }
            apply_connected_line_in(conn, &text_org, &text_integration, &connected, now)
        })
    }

    pub fn apply_connected_line_with_reservation(
        &self,
        org: OrgId,
        integration: IntegrationId,
        reservation: &SyncReservation,
        connected_line: Option<&str>,
        now: i64,
    ) -> TransitionOutcome<LineChangeReport> {
        let Some(connected) = connected_line.and_then(normalize_phone) else {
            return Ok(LineChangeReport::default());
        };
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        let reservation = reservation.clone();
        self.0.write(move |conn| {
            if !reservation_valid(conn, &text_org, &text_integration, &reservation, now)? {
                return Err(StoreError::Domain(DomainError::Conflict {
                    entity: "channel_contact_sync",
                    id: text_integration.clone(),
                    reason: "the sync reservation is no longer valid".to_owned(),
                }));
            }
            apply_connected_line_in(conn, &text_org, &text_integration, &connected, now)
        })
    }
}
