use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use poph_types::{DomainError, OrgId};
use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{Connection, OptionalExtension, params_from_iter};
use serde_json::{Map, Value};

use crate::Store;
use crate::admin_integrations::validate_stored_member_owner;
use crate::contact_names::{
    channel_display_name, format_phone, letter_for, name_is_phone, sort_key_for,
};
use crate::error::{StoreError, TransitionOutcome};
use crate::repos::{refresh_org_contact, saved_candidate_better};

pub const BACKUP_FORMAT: &str = "poph-backup-org";
pub const FORMAT_VERSION: u32 = 2;

struct Table {
    name: &'static str,
    key: &'static [&'static str],
}

const ALWAYS_TABLES: &[Table] = &[
    Table {
        name: "product_categories",
        key: &["id"],
    },
    Table {
        name: "departments",
        key: &["id"],
    },
    Table {
        name: "products",
        key: &["id"],
    },
    Table {
        name: "agents",
        key: &["id"],
    },
    Table {
        name: "agent_product_categories",
        key: &["agent_id", "category_id"],
    },
    Table {
        name: "agent_instructions",
        key: &["agent_id"],
    },
    Table {
        name: "knowledge_groups",
        key: &["id"],
    },
    Table {
        name: "knowledge_items",
        key: &["id"],
    },
    Table {
        name: "agent_knowledge_groups",
        key: &["agent_id", "group_id"],
    },
    Table {
        name: "file_library",
        key: &["id"],
    },
    Table {
        name: "document_templates",
        key: &["file_id"],
    },
    Table {
        name: "integrations",
        key: &["id"],
    },
    Table {
        name: "channel_contact_sync",
        key: &["integration_id"],
    },
    Table {
        name: "flows",
        key: &["id"],
    },
    Table {
        name: "flow_revisions",
        key: &["id"],
    },
    Table {
        name: "flow_revision_documents",
        key: &["revision_id", "component_id"],
    },
    Table {
        name: "agent_flows",
        key: &["agent_id", "flow_id"],
    },
];

const CONVERSATION_TABLES: &[Table] = &[
    Table {
        name: "conversations",
        key: &["id"],
    },
    Table {
        name: "assistant_threads",
        key: &["id"],
    },
    Table {
        name: "messages",
        key: &["id"],
    },
    Table {
        name: "attachments",
        key: &["id"],
    },
    Table {
        name: "turns",
        key: &["id"],
    },
    Table {
        name: "outbox",
        key: &["id"],
    },
    Table {
        name: "inbox",
        key: &["id"],
    },
    Table {
        name: "message_channel_refs",
        key: &["integration_id", "chat_key", "external_id"],
    },
    Table {
        name: "message_replies",
        key: &["message_id"],
    },
    Table {
        name: "message_reactions",
        key: &[
            "integration_id",
            "chat_key",
            "target_external_id",
            "reactor_key",
        ],
    },
    Table {
        name: "message_reaction_events",
        key: &[
            "integration_id",
            "chat_key",
            "source_event_id",
            "reactor_key",
        ],
    },
    Table {
        name: "message_reaction_pending",
        key: &[
            "integration_id",
            "chat_key",
            "target_external_id",
            "reactor_key",
        ],
    },
    Table {
        name: "message_reaction_dirty_chats",
        key: &["integration_id", "chat_key"],
    },
    Table {
        name: "carts",
        key: &["id"],
    },
    Table {
        name: "cart_items",
        key: &["id"],
    },
    Table {
        name: "cases",
        key: &["id"],
    },
    Table {
        name: "case_events",
        key: &["id"],
    },
    Table {
        name: "flow_executions",
        key: &["id"],
    },
    Table {
        name: "flow_execution_steps",
        key: &["id"],
    },
    Table {
        name: "flow_effects",
        key: &["id"],
    },
    Table {
        name: "site_conversation_cursors",
        key: &["conversation_id"],
    },
    Table {
        name: "site_turns",
        key: &["conversation_id", "id"],
    },
    Table {
        name: "site_events",
        key: &["conversation_id", "seq"],
    },
    Table {
        name: "adapter_conversations",
        key: &["id"],
    },
    Table {
        name: "adapter_message_keys",
        key: &["conversation_id", "idempotency_key"],
    },
    Table {
        name: "org_contacts",
        key: &["id"],
    },
    Table {
        name: "org_contact_origins",
        key: &["id"],
    },
    Table {
        name: "channel_contacts",
        key: &["id"],
    },
];

struct NaturalKey {
    table: &'static str,
    column: &'static str,
    resource: &'static str,
}

const NATURAL_KEYS: &[NaturalKey] = &[
    NaturalKey {
        table: "flows",
        column: "slug",
        resource: "flow",
    },
    NaturalKey {
        table: "agents",
        column: "slug",
        resource: "agent",
    },
    NaturalKey {
        table: "products",
        column: "slug",
        resource: "product",
    },
    NaturalKey {
        table: "product_categories",
        column: "name",
        resource: "category",
    },
    NaturalKey {
        table: "departments",
        column: "name",
        resource: "department",
    },
    NaturalKey {
        table: "knowledge_groups",
        column: "name",
        resource: "knowledge group",
    },
];

#[derive(Clone)]
pub struct OrgSnapshot {
    pub org: Value,
    pub tables: BTreeMap<String, Vec<Value>>,
    pub encrypted_secrets: BTreeMap<String, Vec<u8>>,
}

impl fmt::Debug for OrgSnapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OrgSnapshot")
            .field("org", &self.org)
            .field("tables", &self.tables)
            .field(
                "encrypted_secrets",
                &format_args!(
                    "{} integration(s) with a secret",
                    self.encrypted_secrets.len()
                ),
            )
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportTarget {
    Origin,
    Existing(OrgId),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StoredTable {
    pub inserted: u64,
    pub updated: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    pub org: OrgId,
    pub created_org: bool,
    pub tables: BTreeMap<String, StoredTable>,
    pub secrets_to_reenter: u64,
}

impl ImportReport {
    pub fn total(&self) -> u64 {
        self.tables.values().map(|t| t.inserted + t.updated).sum()
    }
}

pub const MAX_UPDATE_EXAMPLES: usize = 5;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportUpdates {
    pub tables: BTreeMap<String, u64>,
    pub total: u64,
    pub examples: Vec<String>,
}

impl ImportUpdates {
    pub fn empty(&self) -> bool {
        self.total == 0
    }

    pub fn summary(&self) -> String {
        self.tables
            .iter()
            .map(|(table, rows)| format!("{table} {rows}"))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn register(&mut self, table: &str, row: &Value) {
        *self.tables.entry(table.to_owned()).or_insert(0) += 1;
        self.total += 1;
        if self.examples.len() < MAX_UPDATE_EXAMPLES {
            self.examples
                .push(format!("{table}: {}", row_identifier(table, row)));
        }
    }
}

pub fn omit_personal_contacts(snapshot: &mut OrgSnapshot) -> u64 {
    let personal: BTreeSet<String> = snapshot
        .tables
        .get("integrations")
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let owner = row.get("owner_actor_id").and_then(Value::as_str)?;
            if owner.is_empty() {
                return None;
            }
            row.get("id").and_then(Value::as_str).map(str::to_owned)
        })
        .collect();
    if personal.is_empty() {
        return 0;
    }
    let mut omitted = 0u64;
    let mut affected_contacts: BTreeSet<String> = BTreeSet::new();
    if let Some(rows) = snapshot.tables.get_mut("org_contact_origins") {
        rows.retain(|row| {
            let personal_origin = row
                .get("integration_id")
                .and_then(Value::as_str)
                .is_some_and(|id| personal.contains(id));
            if personal_origin {
                if let Some(contact) = row.get("org_contact_id").and_then(Value::as_str) {
                    affected_contacts.insert(contact.to_owned());
                }
                false
            } else {
                true
            }
        });
    }
    if let Some(rows) = snapshot.tables.get_mut("channel_contacts") {
        let before = rows.len();
        rows.retain(|row| {
            row.get("integration_id")
                .and_then(Value::as_str)
                .is_none_or(|id| !personal.contains(id))
        });
        omitted += (before - rows.len()) as u64;
    }
    if !affected_contacts.is_empty() {
        let remaining_origins: BTreeSet<String> = snapshot
            .tables
            .get("org_contact_origins")
            .into_iter()
            .flatten()
            .filter_map(|row| {
                row.get("org_contact_id")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .collect();
        if let Some(rows) = snapshot.tables.get_mut("org_contacts") {
            let before = rows.len();
            rows.retain(|row| {
                let id = row.get("id").and_then(Value::as_str);
                !id.is_some_and(|id| {
                    affected_contacts.contains(id) && !remaining_origins.contains(id)
                })
            });
            omitted += (before - rows.len()) as u64;
        }
        recompute_snapshot_org_names(snapshot, &affected_contacts);
    }
    omitted
}

pub fn omit_personal_conversations(snapshot: &mut OrgSnapshot) -> u64 {
    let personal_rows: Vec<Value> = snapshot
        .tables
        .get("conversations")
        .into_iter()
        .flatten()
        .filter(|row| {
            row.get("personal_owner_id")
                .and_then(Value::as_str)
                .is_some_and(|owner| !owner.is_empty())
        })
        .cloned()
        .collect();
    if personal_rows.is_empty() {
        return 0;
    }
    let omitted = personal_rows.len() as u64;
    let conversations: BTreeSet<String> = personal_rows
        .iter()
        .filter_map(|row| snapshot_text(row, "id"))
        .collect();
    let mut chats: BTreeSet<(String, String, String)> = personal_rows
        .iter()
        .filter_map(|row| {
            let org = snapshot_text(row, "org_id")?;
            let integration = snapshot_text(row, "integration_id")?;
            let chat = snapshot_text(row, "external_peer")?;
            Some((org, integration, chat))
        })
        .collect();
    for row in snapshot
        .tables
        .get("message_channel_refs")
        .into_iter()
        .flatten()
    {
        if snapshot_text(row, "conversation_id").is_some_and(|id| conversations.contains(&id))
            && let Some(chat) = chat_of(row)
        {
            chats.insert(chat);
        }
    }
    let messages: BTreeSet<String> = snapshot
        .tables
        .get("messages")
        .into_iter()
        .flatten()
        .filter(|row| {
            snapshot_text(row, "conversation_id").is_some_and(|id| conversations.contains(&id))
        })
        .filter_map(|row| snapshot_text(row, "id"))
        .collect();
    let carts: BTreeSet<String> = snapshot
        .tables
        .get("carts")
        .into_iter()
        .flatten()
        .filter(|row| {
            snapshot_text(row, "conversation_id").is_some_and(|id| conversations.contains(&id))
        })
        .filter_map(|row| snapshot_text(row, "id"))
        .collect();
    let cases: BTreeSet<String> = snapshot
        .tables
        .get("cases")
        .into_iter()
        .flatten()
        .filter(|row| {
            snapshot_text(row, "conversation_id").is_some_and(|id| conversations.contains(&id))
        })
        .filter_map(|row| snapshot_text(row, "id"))
        .collect();
    let executions: BTreeSet<String> = snapshot
        .tables
        .get("flow_executions")
        .into_iter()
        .flatten()
        .filter(|row| snapshot_text(row, "case_id").is_some_and(|id| cases.contains(&id)))
        .filter_map(|row| snapshot_text(row, "id"))
        .collect();
    let conversation_columns = [
        "assistant_threads",
        "messages",
        "turns",
        "outbox",
        "message_channel_refs",
        "message_replies",
        "site_conversation_cursors",
        "site_turns",
        "site_events",
        "adapter_message_keys",
    ];
    for table in conversation_columns {
        if let Some(rows) = snapshot.tables.get_mut(table) {
            rows.retain(|row| {
                !snapshot_text(row, "conversation_id").is_some_and(|id| conversations.contains(&id))
            });
        }
    }
    if let Some(rows) = snapshot.tables.get_mut("adapter_conversations") {
        rows.retain(|row| !snapshot_text(row, "id").is_some_and(|id| conversations.contains(&id)));
    }
    if let Some(rows) = snapshot.tables.get_mut("conversations") {
        rows.retain(|row| !snapshot_text(row, "id").is_some_and(|id| conversations.contains(&id)));
    }
    if let Some(rows) = snapshot.tables.get_mut("attachments") {
        rows.retain(|row| {
            !snapshot_text(row, "message_id").is_some_and(|id| messages.contains(&id))
        });
    }
    if let Some(rows) = snapshot.tables.get_mut("message_channel_refs") {
        rows.retain(|row| {
            !snapshot_text(row, "message_id").is_some_and(|id| messages.contains(&id))
        });
    }
    if let Some(rows) = snapshot.tables.get_mut("message_replies") {
        rows.retain(|row| {
            !snapshot_text(row, "message_id").is_some_and(|id| messages.contains(&id))
                && !snapshot_text(row, "quoted_message_id").is_some_and(|id| messages.contains(&id))
        });
    }
    if let Some(rows) = snapshot.tables.get_mut("message_reactions") {
        rows.retain(|row| {
            !snapshot_text(row, "message_id").is_some_and(|id| messages.contains(&id))
                && !chat_of(row).is_some_and(|chat| chats.contains(&chat))
        });
    }
    for table in [
        "message_reaction_events",
        "message_reaction_pending",
        "message_reaction_dirty_chats",
    ] {
        if let Some(rows) = snapshot.tables.get_mut(table) {
            rows.retain(|row| !chat_of(row).is_some_and(|chat| chats.contains(&chat)));
        }
    }
    if let Some(rows) = snapshot.tables.get_mut("cart_items") {
        rows.retain(|row| !snapshot_text(row, "cart_id").is_some_and(|id| carts.contains(&id)));
    }
    if let Some(rows) = snapshot.tables.get_mut("carts") {
        rows.retain(|row| !snapshot_text(row, "id").is_some_and(|id| carts.contains(&id)));
    }
    if let Some(rows) = snapshot.tables.get_mut("case_events") {
        rows.retain(|row| !snapshot_text(row, "case_id").is_some_and(|id| cases.contains(&id)));
    }
    if let Some(rows) = snapshot.tables.get_mut("flow_execution_steps") {
        rows.retain(|row| {
            !snapshot_text(row, "execution_id").is_some_and(|id| executions.contains(&id))
        });
    }
    if let Some(rows) = snapshot.tables.get_mut("flow_effects") {
        rows.retain(|row| {
            !snapshot_text(row, "case_id").is_some_and(|id| cases.contains(&id))
                && !snapshot_text(row, "execution_id").is_some_and(|id| executions.contains(&id))
        });
    }
    if let Some(rows) = snapshot.tables.get_mut("flow_executions") {
        rows.retain(|row| !snapshot_text(row, "case_id").is_some_and(|id| cases.contains(&id)));
    }
    if let Some(rows) = snapshot.tables.get_mut("cases") {
        rows.retain(|row| !snapshot_text(row, "id").is_some_and(|id| cases.contains(&id)));
    }
    omitted
}

fn chat_of(row: &Value) -> Option<(String, String, String)> {
    Some((
        snapshot_text(row, "org_id")?,
        snapshot_text(row, "integration_id")?,
        snapshot_text(row, "chat_key")?,
    ))
}

fn snapshot_text(row: &Value, key: &str) -> Option<String> {
    row.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn snapshot_int(row: &Value, key: &str) -> Option<i64> {
    row.get(key).and_then(Value::as_i64)
}

fn recompute_snapshot_org_names(snapshot: &mut OrgSnapshot, affected: &BTreeSet<String>) {
    let channel_rows: Vec<Value> = snapshot
        .tables
        .get("channel_contacts")
        .cloned()
        .unwrap_or_default();
    let origin_rows: Vec<Value> = snapshot
        .tables
        .get("org_contact_origins")
        .cloned()
        .unwrap_or_default();
    let Some(contacts) = snapshot.tables.get_mut("org_contacts") else {
        return;
    };
    for contact in contacts {
        let Some(contact_id) = contact.get("id").and_then(Value::as_str).map(str::to_owned) else {
            continue;
        };
        if !affected.contains(&contact_id) {
            continue;
        }
        let mut candidates = Vec::new();
        for origin in &origin_rows {
            if origin.get("org_contact_id").and_then(Value::as_str) != Some(contact_id.as_str()) {
                continue;
            }
            let Some(integration) = origin.get("integration_id").and_then(Value::as_str) else {
                continue;
            };
            let Some(external_key) = origin.get("external_key").and_then(Value::as_str) else {
                continue;
            };
            if let Some(channel) = channel_rows.iter().find(|row| {
                row.get("integration_id").and_then(Value::as_str) == Some(integration)
                    && row.get("external_key").and_then(Value::as_str) == Some(external_key)
            }) {
                candidates.push(channel.clone());
            }
        }
        if candidates.is_empty() {
            continue;
        }
        let current_phone = snapshot_text(contact, "phone");
        let resolved_phone = current_phone.clone().or_else(|| {
            candidates
                .iter()
                .find_map(|row| snapshot_text(row, "phone"))
        });
        let mut saved_name: Option<String> = None;
        let mut saved_at: Option<i64> = None;
        for row in &candidates {
            if let Some(name) = snapshot_text(row, "address_book_name")
                && !name_is_phone(
                    &name,
                    resolved_phone.as_deref(),
                    row.get("external_key")
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                )
                && saved_candidate_better(
                    &Some(name.clone()),
                    snapshot_int(row, "address_book_name_at"),
                    &saved_name,
                    saved_at,
                )
            {
                saved_name = Some(name);
                saved_at = snapshot_int(row, "address_book_name_at");
            }
        }
        let resolved_name = if let Some(name) = saved_name {
            name
        } else {
            let mut business: Option<String> = None;
            let mut business_at: Option<i64> = None;
            for row in &candidates {
                if let Some(name) = snapshot_text(row, "business_name")
                    && (business.is_none()
                        || snapshot_int(row, "business_name_at") > business_at
                        || (snapshot_int(row, "business_name_at") == business_at
                            && business_at.is_none()))
                {
                    business = Some(name);
                    business_at = snapshot_int(row, "business_name_at");
                }
            }
            if let Some(name) = business {
                name
            } else {
                let mut profile: Option<String> = None;
                let mut profile_at: Option<i64> = None;
                for row in &candidates {
                    if let Some(name) = snapshot_text(row, "profile_name")
                        && (profile.is_none()
                            || snapshot_int(row, "profile_name_at") > profile_at
                            || (snapshot_int(row, "profile_name_at") == profile_at
                                && profile_at.is_none()))
                    {
                        profile = Some(name);
                        profile_at = snapshot_int(row, "profile_name_at");
                    }
                }
                if let Some(name) = profile {
                    name
                } else if let Some(phone) =
                    resolved_phone.as_deref().filter(|value| !value.is_empty())
                {
                    format_phone(phone)
                } else {
                    candidates
                        .first()
                        .and_then(|row| snapshot_text(row, "external_key"))
                        .filter(|value| !value.is_empty())
                        .or_else(|| snapshot_text(contact, "name"))
                        .unwrap_or_default()
                }
            }
        };
        let sort_key = sort_key_for(&resolved_name);
        let letter = letter_for(&sort_key);
        if let Some(object) = contact.as_object_mut() {
            object.insert("name".to_owned(), Value::String(resolved_name));
            object.insert("letter".to_owned(), Value::String(letter));
            object.insert("sort_key".to_owned(), Value::String(sort_key));
            if current_phone.is_none()
                && let Some(phone) = resolved_phone
            {
                object.insert("phone".to_owned(), Value::String(phone));
            }
        }
    }
}

impl Store {
    pub fn org_snapshot(
        &self,
        org: OrgId,
        with_conversations: bool,
    ) -> TransitionOutcome<OrgSnapshot> {
        let tables: Vec<&'static Table> = ALWAYS_TABLES
            .iter()
            .chain(CONVERSATION_TABLES.iter().filter(|_| with_conversations))
            .collect();
        self.read(move |conn| {
            conn.execute_batch("BEGIN DEFERRED")?;
            let result = (|| {
                let org_row = read_org(conn, org)?;
                let mut snapshot = BTreeMap::new();
                for table in tables {
                    let rows = read_table(conn, table.name, org)?;
                    if !rows.is_empty()
                        || !(table.name.starts_with("site_")
                            || table.name == "channel_contact_sync")
                    {
                        snapshot.insert(table.name.to_owned(), rows);
                    }
                }
                let encrypted_secrets = read_encrypted_secrets(conn, org)?;
                Ok(OrgSnapshot {
                    org: org_row,
                    tables: snapshot,
                    encrypted_secrets,
                })
            })();
            match result {
                Ok(snapshot) => {
                    conn.execute_batch("COMMIT")?;
                    Ok(snapshot)
                }
                Err(error) => {
                    let _ = conn.execute_batch("ROLLBACK");
                    Err(error)
                }
            }
        })
    }

    pub fn import_snapshot(
        &self,
        snapshot: OrgSnapshot,
        target: ImportTarget,
    ) -> TransitionOutcome<ImportReport> {
        self.write(move |conn| import(conn, &snapshot, target))
    }

    pub fn import_protected_snapshot(
        &self,
        snapshot: OrgSnapshot,
        target: ImportTarget,
        overwrite: bool,
    ) -> TransitionOutcome<std::result::Result<ImportReport, ImportUpdates>> {
        self.write(move |conn| {
            let (org, created) = import_destination(conn, &snapshot, target)?;
            check_natural_keys(conn, &snapshot, org, created)?;
            if !overwrite {
                let updates = import_updates(conn, &snapshot, target)?;
                if !updates.empty() {
                    return Ok(Err(updates));
                }
            }
            import(conn, &snapshot, target).map(Ok)
        })
    }

    pub fn check_import_conflicts(
        &self,
        snapshot: &OrgSnapshot,
        target: ImportTarget,
    ) -> TransitionOutcome<Vec<String>> {
        self.read(|conn| {
            let (org_id, created_org) = import_destination(conn, snapshot, target)?;
            natural_key_conflicts(conn, snapshot, org_id, created_org)
        })
    }

    pub fn check_import_updates(
        &self,
        snapshot: &OrgSnapshot,
        target: ImportTarget,
    ) -> TransitionOutcome<ImportUpdates> {
        self.read(|conn| import_updates(conn, snapshot, target))
    }
}

fn read_org(conn: &Connection, org: OrgId) -> TransitionOutcome<Value> {
    let mut query = conn.prepare("SELECT * FROM orgs WHERE id = ?1")?;
    let columns = column_names(&query);
    let mut rows = query.query([org.to_string()])?;
    match rows.next()? {
        Some(row) => row_json("orgs", &columns, row),
        None => Err(DomainError::NotFound {
            entity: "org",
            id: org.to_string(),
        }
        .into()),
    }
}

fn read_table(conn: &Connection, table: &str, org: OrgId) -> TransitionOutcome<Vec<Value>> {
    let sql = if table == "integrations" {
        "SELECT *, secrets_enc IS NOT NULL AS has_secret FROM integrations \
         WHERE org_id = ?1 ORDER BY rowid"
            .to_owned()
    } else if table == "channel_contact_sync" {
        "SELECT org_id, integration_id, paused, ignore_before FROM channel_contact_sync \
         WHERE org_id = ?1 AND (paused <> 0 OR ignore_before IS NOT NULL) ORDER BY rowid"
            .to_owned()
    } else if table == "attachments" {
        "SELECT * FROM attachments \
         WHERE org_id = ?1 AND media_state <> 'pending' ORDER BY rowid"
            .to_owned()
    } else {
        format!("SELECT * FROM {table} WHERE org_id = ?1 ORDER BY rowid")
    };
    let mut query = conn.prepare(&sql)?;
    let columns = column_names(&query);
    let mut rows = query.query([org.to_string()])?;
    let mut values = Vec::new();
    while let Some(row) = rows.next()? {
        values.push(row_json(table, &columns, row)?);
    }
    if table == "messages" {
        let pending: std::collections::HashSet<String> = {
            let mut statement = conn.prepare(
                "SELECT id FROM attachments
                  WHERE org_id = ?1 AND media_state = 'pending'",
            )?;
            let rows = statement.query_map([org.to_string()], |row| row.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        if !pending.is_empty() {
            for row in &mut values {
                prune_pending_attachment_ids(row, &pending);
            }
        }
    }
    Ok(values)
}

fn prune_pending_attachment_ids(row: &mut Value, pending: &std::collections::HashSet<String>) {
    let Some(object) = row.as_object_mut() else {
        return;
    };
    let Some(Value::String(text)) = object.get("attachments_json") else {
        return;
    };
    let Ok(ids) = serde_json::from_str::<Vec<String>>(text) else {
        return;
    };
    let total = ids.len();
    let kept: Vec<String> = ids.into_iter().filter(|id| !pending.contains(id)).collect();
    if kept.len() == total {
        return;
    }
    if let Ok(serialized) = serde_json::to_string(&kept) {
        object.insert("attachments_json".to_owned(), Value::String(serialized));
    }
}

fn read_encrypted_secrets(
    conn: &Connection,
    org: OrgId,
) -> TransitionOutcome<BTreeMap<String, Vec<u8>>> {
    let mut query = conn.prepare(
        "SELECT id, secrets_enc FROM integrations \
         WHERE org_id = ?1 AND secrets_enc IS NOT NULL",
    )?;
    let mut rows = query.query([org.to_string()])?;
    let mut map = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let blob: Vec<u8> = row.get(1)?;
        map.insert(id, blob);
    }
    Ok(map)
}

fn column_names(query: &rusqlite::Statement<'_>) -> Vec<String> {
    query.column_names().map(str::to_owned).collect()
}

fn row_json(table: &str, columns: &[String], row: &rusqlite::Row<'_>) -> TransitionOutcome<Value> {
    let mut object = Map::new();
    for (index, column) in columns.iter().enumerate() {
        if table == "integrations" && column == "secrets_enc" {
            continue;
        }
        object.insert(
            column.clone(),
            value_json(table, column, row.get_ref(index)?)?,
        );
    }
    if table == "file_library" || table == "attachments" {
        object.remove("blob_path");
    }
    if table == "attachments" {
        let blobless = object
            .get("sha256")
            .and_then(Value::as_str)
            .is_none_or(str::is_empty);
        if blobless {
            object.remove("sha256");
        }
    }
    if table == "integrations"
        && let Some(value) = object.get_mut("has_secret")
    {
        *value = Value::Bool(value.as_i64().is_some_and(|number| number != 0));
    }
    Ok(Value::Object(object))
}

fn value_json(table: &str, column: &str, value: ValueRef<'_>) -> TransitionOutcome<Value> {
    Ok(match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(number) => Value::from(number),
        ValueRef::Real(number) => serde_json::Number::from_f64(number)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        ValueRef::Text(text) => {
            let text = std::str::from_utf8(text).map_err(|_| {
                StoreError::Internal(format!("column `{column}` of `{table}` is not UTF-8 text"))
            })?;
            Value::String(text.to_owned())
        }
        ValueRef::Blob(_) => {
            return Err(StoreError::Internal(format!(
                "column `{column}` of `{table}` is binary and should not go into the backup"
            )));
        }
    })
}

fn import(
    conn: &Connection,
    snapshot: &OrgSnapshot,
    target: ImportTarget,
) -> TransitionOutcome<ImportReport> {
    let (org_id, created_org) = import_destination(conn, snapshot, target)?;

    check_natural_keys(conn, snapshot, org_id, created_org)?;
    reconcile_destination_contacts(conn, snapshot, org_id)?;

    if matches!(target, ImportTarget::Origin) {
        write_org(conn, &snapshot.org, org_id)?;
    }

    let mut report = ImportReport {
        org: org_id,
        created_org,
        tables: BTreeMap::new(),
        secrets_to_reenter: 0,
    };
    let order: Vec<&'static Table> = ALWAYS_TABLES
        .iter()
        .chain(CONVERSATION_TABLES.iter())
        .collect();
    let derives_personal_owner = snapshot.tables.get("conversations").is_some_and(|rows| {
        !rows.is_empty()
            && rows
                .iter()
                .all(|row| row.get("personal_owner_id").is_none())
    });
    let mut org_contact_ids: BTreeMap<String, String> = BTreeMap::new();
    let mut contacts_imported = false;
    let source_origins: BTreeMap<String, Vec<(String, String)>> = snapshot
        .tables
        .get("org_contact_origins")
        .into_iter()
        .flatten()
        .filter_map(|row| {
            Some((
                row.get("org_contact_id")
                    .and_then(Value::as_str)?
                    .to_owned(),
                (
                    row.get("integration_id")
                        .and_then(Value::as_str)?
                        .to_owned(),
                    row.get("external_key").and_then(Value::as_str)?.to_owned(),
                ),
            ))
        })
        .fold(BTreeMap::new(), |mut map, (contact, origin)| {
            map.entry(contact).or_insert_with(Vec::new).push(origin);
            map
        });
    for table in &order {
        let Some(rows) = snapshot.tables.get(table.name) else {
            continue;
        };
        let columns = table_columns(conn, table.name)?;
        let mut stored = StoredTable::default();
        for row in rows {
            let updated = match table.name {
                "channel_contact_sync" => write_sync_marks(conn, org_id, row, &columns)?,
                "org_contacts" => {
                    contacts_imported = true;
                    write_org_contact(
                        conn,
                        org_id,
                        row,
                        &columns,
                        &mut org_contact_ids,
                        &source_origins,
                    )?
                }
                "org_contact_origins" => {
                    contacts_imported = true;
                    write_org_contact_origin(conn, org_id, row, &columns, &org_contact_ids)?
                }
                "channel_contacts" => {
                    contacts_imported = true;
                    write_channel_contact(conn, org_id, row, &columns)?
                }
                _ => {
                    let updated = write_row(conn, table, org_id, row, &columns)?;
                    if table.name == "conversations" && derives_personal_owner {
                        derive_legacy_personal_owner(conn, org_id, row)?;
                    }
                    updated
                }
            };
            if updated {
                stored.updated += 1;
            } else {
                stored.inserted += 1;
            }
        }
        if table.name == "integrations" {
            let with_secret = rows
                .iter()
                .filter(|row| row.get("has_secret") == Some(&Value::Bool(true)))
                .count() as u64;
            report.secrets_to_reenter += with_secret;
        }
        report.tables.insert(table.name.to_owned(), stored);
    }
    if contacts_imported {
        refresh_all_org_contacts(conn, org_id)?;
    }
    validate_imported_integration_owners(conn, org_id)?;
    if !snapshot.tables.contains_key("cases") && snapshot.tables.contains_key("conversations") {
        conn.execute_batch(&format!(r#"INSERT INTO cases
            (id, org_id, conversation_id, agent_id, channel, external_peer, status, opened_at, closed_at, closed_by, closed_reason, version)
            SELECT lower(substr(printf('%012x', max(c.created_at, 0)), 1, 8) || '-' ||
                substr(printf('%012x', max(c.created_at, 0)), 9, 4) || '-7' ||
                substr(hex(randomblob(2)), 1, 3) || '-' ||
                substr('89ab', 1 + (random() & 3), 1) || substr(hex(randomblob(2)), 1, 3) || '-' || hex(randomblob(6))),
                c.org_id, c.id, c.agent_id, c.channel, c.external_peer,
                CASE WHEN c.status = 'closed' THEN 'closed' ELSE 'open' END, c.created_at,
                CASE WHEN c.status = 'closed' THEN c.updated_at END,
                CASE WHEN c.status = 'closed' THEN 'migracao' END,
                CASE WHEN c.status = 'closed' THEN 'conversation imported from a previous backup' END, 1
            FROM conversations c WHERE c.org_id = '{}' AND c.channel <> 'site' AND NOT EXISTS
                (SELECT 1 FROM cases f WHERE f.conversation_id = c.id);"#, org_id))?;
    }
    if let Some(conversations) = snapshot.tables.get("conversations") {
        for conversation in conversations {
            if conversation.get("channel").and_then(Value::as_str) == Some("site") {
                continue;
            }
            let id = conversation
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    StoreError::Domain(DomainError::Validation {
                        field: "backup",
                        reason: "conversation without an id".to_owned(),
                    })
                })?;
            let exists: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM cases WHERE org_id = ?1 AND conversation_id = ?2)",
                rusqlite::params![org_id.to_string(), id],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(StoreError::Domain(DomainError::Validation {
                    field: "backup",
                    reason: "imported conversation without a matching case".to_owned(),
                }));
            }
        }
    }
    for name in snapshot.tables.keys() {
        if known_table(name).is_none() {
            return Err(StoreError::Domain(DomainError::Validation {
                field: "backup",
                reason: format!(
                    "the file carries table `{name}`, which is not part of the format of this version"
                ),
            }));
        }
    }
    validate_imported_message_replies(conn, org_id)?;
    Ok(report)
}

fn backup_validation(reason: impl Into<String>) -> StoreError {
    StoreError::Domain(DomainError::Validation {
        field: "backup",
        reason: reason.into(),
    })
}

fn unknown_column_error(table: &str, column: &str) -> StoreError {
    backup_validation(format!(
        "the file carries column `{column}` in `{table}`, which does not exist in this version of the schema (file from a newer version?)"
    ))
}

fn row_object_checked(
    table: &str,
    row: &Value,
    columns: &BTreeSet<String>,
) -> TransitionOutcome<Map<String, Value>> {
    let object = row_object(table, row)?;
    for name in object.keys() {
        if !columns.contains(name.as_str()) {
            return Err(unknown_column_error(table, name));
        }
    }
    Ok(object)
}

fn text_field(
    table: &str,
    column: &str,
    object: &Map<String, Value>,
    required: bool,
) -> TransitionOutcome<Option<String>> {
    match object.get(column) {
        None | Some(Value::Null) => {
            if required {
                Err(backup_validation(format!(
                    "row of `{table}` without the key `{column}`"
                )))
            } else {
                Ok(None)
            }
        }
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(backup_validation(format!(
            "the value of `{table}.{column}` is not text"
        ))),
    }
}

fn int_field(
    table: &str,
    column: &str,
    object: &Map<String, Value>,
    required: bool,
) -> TransitionOutcome<Option<i64>> {
    match object.get(column) {
        None | Some(Value::Null) => {
            if required {
                Err(backup_validation(format!(
                    "row of `{table}` without the key `{column}`"
                )))
            } else {
                Ok(None)
            }
        }
        Some(Value::Number(number)) => number.as_i64().map(Some).ok_or_else(|| {
            backup_validation(format!("the value of `{table}.{column}` is not an integer"))
        }),
        Some(Value::Bool(value)) => Ok(Some(i64::from(*value))),
        Some(_) => Err(backup_validation(format!(
            "the value of `{table}.{column}` is not an integer"
        ))),
    }
}

fn ensure_integration_in_org(
    conn: &Connection,
    org: &str,
    integration: &str,
) -> TransitionOutcome<()> {
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM integrations WHERE org_id = ?1 AND id = ?2)",
        rusqlite::params![org, integration],
        |row| row.get(0),
    )?;
    if exists {
        Ok(())
    } else {
        Err(backup_validation(
            "the row points to a channel that does not belong to the target organization",
        ))
    }
}

fn imported_wins(imported_at: Option<i64>, destination_at: Option<i64>) -> bool {
    match (imported_at, destination_at) {
        (Some(left), Some(right)) => left >= right,
        (Some(_), None) => true,
        (None, None) => true,
        (None, Some(_)) => false,
    }
}

fn pick_imported(
    imported: Option<String>,
    imported_at: Option<i64>,
    destination: Option<String>,
    destination_at: Option<i64>,
) -> (Option<String>, Option<i64>) {
    if imported.is_none() {
        return (destination, destination_at);
    }
    if destination.is_none() || imported_wins(imported_at, destination_at) {
        (imported, imported_at)
    } else {
        (destination, destination_at)
    }
}

#[derive(Debug, Clone)]
struct ChannelRowData {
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

fn channel_row_from_object(
    table: &str,
    object: &Map<String, Value>,
) -> TransitionOutcome<ChannelRowData> {
    Ok(ChannelRowData {
        id: text_field(table, "id", object, true)?.unwrap_or_default(),
        external_key: text_field(table, "external_key", object, true)?.unwrap_or_default(),
        line_phone: text_field(table, "line_phone", object, false)?,
        line_phone_at: int_field(table, "line_phone_at", object, false)?,
        phone: text_field(table, "phone", object, false)?,
        alias: text_field(table, "alias", object, false)?,
        address_book_name: text_field(table, "address_book_name", object, false)?,
        address_book_name_at: int_field(table, "address_book_name_at", object, false)?,
        business_name: text_field(table, "business_name", object, false)?,
        business_name_at: int_field(table, "business_name_at", object, false)?,
        profile_name: text_field(table, "profile_name", object, false)?,
        profile_name_at: int_field(table, "profile_name_at", object, false)?,
        display_name: text_field(table, "display_name", object, true)?.unwrap_or_default(),
        letter: text_field(table, "letter", object, true)?.unwrap_or_default(),
        sort_key: text_field(table, "sort_key", object, true)?.unwrap_or_default(),
        details_json: text_field(table, "details_json", object, false)?
            .unwrap_or_else(|| "{}".to_owned()),
        details_at: int_field(table, "details_at", object, false)?,
        first_seen_at: int_field(table, "first_seen_at", object, true)?.unwrap_or(0),
        last_seen_at: int_field(table, "last_seen_at", object, true)?.unwrap_or(0),
        created_at: int_field(table, "created_at", object, true)?.unwrap_or(0),
        updated_at: int_field(table, "updated_at", object, true)?.unwrap_or(0),
        first_contact_at: int_field(table, "first_contact_at", object, false)?,
        last_contact_at: int_field(table, "last_contact_at", object, false)?,
    })
}

fn channel_row_data_from_query(row: &rusqlite::Row<'_>) -> rusqlite::Result<ChannelRowData> {
    Ok(ChannelRowData {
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

fn merge_import_contact_dates(
    destination_first: Option<i64>,
    destination_last: Option<i64>,
    source_first: Option<i64>,
    source_last: Option<i64>,
) -> (Option<i64>, Option<i64>) {
    let first = match (destination_first, source_first) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (Some(left), None) => Some(left),
        (None, Some(right)) => Some(right),
        (None, None) => None,
    };
    let last = match (destination_last, source_last) {
        (Some(left), Some(right)) => Some(left.max(right)),
        (Some(left), None) => Some(left),
        (None, Some(right)) => Some(right),
        (None, None) => None,
    };
    (first, last)
}

fn latest_named_value(
    left: &Option<String>,
    left_at: Option<i64>,
    right: &Option<String>,
    right_at: Option<i64>,
) -> (Option<String>, Option<i64>) {
    if right.is_none() {
        return (left.clone(), left_at);
    }
    if left.is_none() {
        return (right.clone(), right_at);
    }
    match (left_at, right_at) {
        (Some(left_time), Some(right_time)) if right_time > left_time => (right.clone(), right_at),
        (Some(_), None) => (left.clone(), left_at),
        (None, Some(_)) => (right.clone(), right_at),
        _ => (left.clone(), left_at),
    }
}

fn merge_channel_row_into(state: &mut ChannelRowData, other: &ChannelRowData) {
    if state.phone.is_none() {
        state.phone = other.phone.clone();
    }
    if state.alias.is_none() {
        state.alias = other.alias.clone();
    }
    if saved_candidate_better(
        &other.address_book_name,
        other.address_book_name_at,
        &state.address_book_name,
        state.address_book_name_at,
    ) {
        state.address_book_name = other.address_book_name.clone();
        state.address_book_name_at = other.address_book_name_at;
    }
    let (business, business_at) = latest_named_value(
        &state.business_name,
        state.business_name_at,
        &other.business_name,
        other.business_name_at,
    );
    state.business_name = business;
    state.business_name_at = business_at;
    let (profile, profile_at) = latest_named_value(
        &state.profile_name,
        state.profile_name_at,
        &other.profile_name,
        other.profile_name_at,
    );
    state.profile_name = profile;
    state.profile_name_at = profile_at;
    let (line_phone, line_phone_at) = latest_named_value(
        &state.line_phone,
        state.line_phone_at,
        &other.line_phone,
        other.line_phone_at,
    );
    state.line_phone = line_phone;
    state.line_phone_at = line_phone_at;
    if other.details_json != "{}"
        && (state.details_json == "{}" || imported_wins(other.details_at, state.details_at))
    {
        state.details_json = other.details_json.clone();
        state.details_at = other.details_at;
    }
    state.first_seen_at = state.first_seen_at.min(other.first_seen_at);
    state.last_seen_at = state.last_seen_at.max(other.last_seen_at);
    state.created_at = state.created_at.min(other.created_at);
    state.updated_at = state.updated_at.max(other.updated_at);
    let (first_contact, last_contact) = merge_import_contact_dates(
        state.first_contact_at,
        state.last_contact_at,
        other.first_contact_at,
        other.last_contact_at,
    );
    state.first_contact_at = first_contact;
    state.last_contact_at = last_contact;
}

fn destination_channel_candidates(
    conn: &Connection,
    org: &str,
    integration: &str,
    source: &ChannelRowData,
) -> TransitionOutcome<Vec<ChannelRowData>> {
    let mut statement = conn.prepare(
        "SELECT id, external_key, line_phone, line_phone_at, phone, alias,
                address_book_name, address_book_name_at, business_name, business_name_at,
                profile_name, profile_name_at, display_name, letter, sort_key, details_json,
                details_at, first_seen_at, last_seen_at, created_at, updated_at,
                first_contact_at, last_contact_at
           FROM channel_contacts
          WHERE org_id = ?1 AND integration_id = ?2
            AND (id = ?3 OR external_key = ?4 OR external_key = ?5
                 OR alias = ?4 OR alias = ?5 OR alias = ?6
                 OR phone = ?4 OR phone = ?5 OR phone = ?6)
          ORDER BY created_at, id",
    )?;
    let rows = statement.query_map(
        rusqlite::params![
            org,
            integration,
            source.id,
            source.external_key,
            source.alias,
            source.phone
        ],
        channel_row_data_from_query,
    )?;
    let mut candidates = Vec::new();
    for row in rows {
        candidates.push(row?);
    }
    Ok(candidates)
}

fn merge_destination_contacts(
    conn: &Connection,
    org_id: OrgId,
    integration: &str,
    source: &ChannelRowData,
    candidates: &[ChannelRowData],
    source_origin_ids: &BTreeSet<String>,
    now: i64,
) -> TransitionOutcome<()> {
    if candidates.len() <= 1 {
        return Ok(());
    }
    let org = org_id.to_string();
    let phone = candidates
        .iter()
        .find_map(|candidate| candidate.phone.clone())
        .or_else(|| source.phone.clone());
    let canonical_key = phone.clone().unwrap_or_else(|| source.external_key.clone());
    let survivor_index = candidates
        .iter()
        .position(|candidate| candidate.id == source.id)
        .or_else(|| {
            candidates
                .iter()
                .position(|candidate| candidate.external_key == canonical_key)
        })
        .or_else(|| {
            candidates
                .iter()
                .position(|candidate| candidate.phone.is_some())
        })
        .unwrap_or(0);
    let survivor = candidates[survivor_index].clone();
    let mut state = survivor.clone();
    for (index, other) in candidates.iter().enumerate() {
        if index != survivor_index {
            merge_channel_row_into(&mut state, other);
        }
    }
    state.phone = phone.clone().or_else(|| state.phone.clone());
    state.external_key = canonical_key.clone();
    let mut alias = state.alias.clone();
    for candidate in candidates {
        if alias.is_none() {
            alias = candidate.alias.clone();
        }
    }
    if alias.is_none() {
        alias = source.alias.clone();
    }
    for candidate in candidates
        .iter()
        .map(|candidate| candidate.external_key.clone())
        .chain(std::iter::once(source.external_key.clone()))
    {
        if alias.is_none() && candidate != canonical_key && Some(&candidate) != phone.as_ref() {
            alias = Some(candidate);
        }
    }
    if alias.as_deref() == Some(canonical_key.as_str()) || alias == phone {
        alias = None;
    }
    state.alias = alias;
    let display_name = channel_display_name(
        state.address_book_name.as_deref(),
        state.business_name.as_deref(),
        state.profile_name.as_deref(),
        state.phone.as_deref(),
        &state.external_key,
    );
    let sort_key = sort_key_for(&display_name);
    let letter = letter_for(&sort_key);
    state.display_name = display_name;
    state.sort_key = sort_key;
    state.letter = letter;

    let mut keys: BTreeSet<String> = BTreeSet::new();
    keys.insert(source.external_key.clone());
    if let Some(alias) = &source.alias {
        keys.insert(alias.clone());
    }
    for candidate in candidates {
        keys.insert(candidate.external_key.clone());
        if let Some(alias) = &candidate.alias {
            keys.insert(alias.clone());
        }
    }
    let mut candidate_org_ids: BTreeSet<String> = BTreeSet::new();
    {
        let placeholders: Vec<String> = keys
            .iter()
            .enumerate()
            .map(|(index, _)| format!("?{}", index + 3))
            .collect();
        let sql = format!(
            "SELECT DISTINCT org_contact_id FROM org_contact_origins
              WHERE org_id = ?1 AND integration_id = ?2
                AND external_key IN ({})",
            placeholders.join(", ")
        );
        let mut parameters = vec![org.clone(), integration.to_owned()];
        parameters.extend(keys.iter().cloned());
        let mut statement = conn.prepare(&sql)?;
        let rows = statement.query_map(rusqlite::params_from_iter(parameters.iter()), |row| {
            row.get::<_, String>(0)
        })?;
        for row in rows {
            candidate_org_ids.insert(row?);
        }
    }
    if let Some(phone) = phone.as_deref() {
        let identity = format!("phone:{phone}");
        let mut statement = conn.prepare(
            "SELECT id FROM org_contacts
              WHERE org_id = ?1 AND (identity = ?2 OR phone = ?3)
              ORDER BY id",
        )?;
        let rows = statement.query_map(rusqlite::params![org, identity, phone], |row| {
            row.get::<_, String>(0)
        })?;
        for row in rows {
            candidate_org_ids.insert(row?);
        }
    }
    let mut survivor_org: Option<String> = None;
    if !candidate_org_ids.is_empty() {
        if let Some(phone) = phone.as_deref() {
            let identity = format!("phone:{phone}");
            let mut statement = conn.prepare(
                "SELECT id FROM org_contacts
                  WHERE org_id = ?1 AND identity = ?2
                  ORDER BY id LIMIT 1",
            )?;
            let found: Option<String> = statement
                .query_row(rusqlite::params![org, identity], |row| row.get(0))
                .optional()
                .map_err(StoreError::from)?;
            if let Some(found) = found
                && candidate_org_ids.contains(&found)
            {
                survivor_org = Some(found);
            }
        }
        let survivor_org_id = match survivor_org {
            Some(found) => found,
            None => candidate_org_ids.iter().next().cloned().unwrap_or_default(),
        };
        type OriginData = (
            String,
            String,
            Option<String>,
            String,
            String,
            String,
            i64,
            i64,
        );
        let mut origins: Vec<OriginData> = Vec::new();
        {
            let placeholders: Vec<String> = candidate_org_ids
                .iter()
                .enumerate()
                .map(|(index, _)| format!("?{}", index + 2))
                .collect();
            let sql = format!(
                "SELECT id, org_contact_id, integration_id, external_key, label, kind,
                        first_contact_at, last_contact_at
                   FROM org_contact_origins
                  WHERE org_id = ?1 AND org_contact_id IN ({})
                  ORDER BY id",
                placeholders.join(", ")
            );
            let mut parameters = vec![org.clone()];
            parameters.extend(candidate_org_ids.iter().cloned());
            let mut statement = conn.prepare(&sql)?;
            let rows =
                statement.query_map(rusqlite::params_from_iter(parameters.iter()), |row| {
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
                })?;
            for row in rows {
                origins.push(row?);
            }
        }
        let mut live_groups: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
        let mut removed_origins: Vec<usize> = Vec::new();
        for (index, origin) in origins.iter().enumerate() {
            if let Some(integration_id) = origin.2.as_deref() {
                let target_key = if integration_id == integration && keys.contains(&origin.3) {
                    canonical_key.clone()
                } else {
                    origin.3.clone()
                };
                live_groups
                    .entry((integration_id.to_owned(), target_key))
                    .or_default()
                    .push(index);
            } else {
                removed_origins.push(index);
            }
        }
        for ((integration_id, target_key), group) in &live_groups {
            let keeper = group
                .iter()
                .copied()
                .find(|index| {
                    origins[*index].1 == survivor_org_id
                        && origins[*index].3 == *target_key
                        && origins[*index].2.as_deref() == Some(integration_id.as_str())
                })
                .or_else(|| {
                    group
                        .iter()
                        .copied()
                        .find(|index| source_origin_ids.contains(&origins[*index].0))
                })
                .unwrap_or(group[0]);
            let mut first = i64::MAX;
            let mut last = i64::MIN;
            let mut label = String::new();
            let mut kind = String::new();
            for index in group {
                let origin = &origins[*index];
                first = first.min(origin.6);
                last = last.max(origin.7);
                if label.is_empty() && !origin.4.is_empty() {
                    label = origin.4.clone();
                }
                if kind.is_empty() && !origin.5.is_empty() {
                    kind = origin.5.clone();
                }
            }
            let keeper_label = &origins[keeper].4;
            let keeper_kind = &origins[keeper].5;
            if !keeper_label.is_empty() {
                label = keeper_label.clone();
            }
            if !keeper_kind.is_empty() {
                kind = keeper_kind.clone();
            }
            for index in group {
                if *index != keeper {
                    conn.execute(
                        "DELETE FROM org_contact_origins WHERE org_id = ?1 AND id = ?2",
                        rusqlite::params![org, origins[*index].0],
                    )
                    .map_err(|error| StoreError::from_write("org_contact_origins", error))?;
                }
            }
            conn.execute(
                "UPDATE org_contact_origins
                    SET org_contact_id = ?3, external_key = ?4, first_contact_at = ?5,
                        last_contact_at = ?6, label = ?7, kind = ?8
                  WHERE org_id = ?1 AND id = ?2",
                rusqlite::params![
                    org,
                    origins[keeper].0,
                    survivor_org_id,
                    target_key,
                    first,
                    last,
                    label,
                    kind,
                ],
            )
            .map_err(|error| StoreError::from_write("org_contact_origins", error))?;
        }
        for index in &removed_origins {
            conn.execute(
                "UPDATE org_contact_origins SET org_contact_id = ?3
                  WHERE org_id = ?1 AND id = ?2",
                rusqlite::params![org, origins[*index].0, survivor_org_id],
            )
            .map_err(|error| StoreError::from_write("org_contact_origins", error))?;
        }
        let mut merged_identity: Option<String> = None;
        if let Some(phone) = phone.as_deref() {
            merged_identity = Some(format!("phone:{phone}"));
        }
        let survivor_org_row: Option<(String, Option<String>, i64, i64, i64, i64)> = conn
            .query_row(
                "SELECT identity, phone, first_contact_at, last_contact_at, created_at, updated_at
                   FROM org_contacts WHERE org_id = ?1 AND id = ?2",
                rusqlite::params![org, survivor_org_id],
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
        if let Some((identity, existing_phone, mut first, mut last, mut created, mut updated)) =
            survivor_org_row
        {
            let mut absorbed_rows: Vec<(i64, i64, i64, i64)> = Vec::new();
            for other_id in candidate_org_ids
                .iter()
                .filter(|id| **id != survivor_org_id)
            {
                let row: Option<(i64, i64, i64, i64)> = conn
                    .query_row(
                        "SELECT first_contact_at, last_contact_at, created_at, updated_at
                           FROM org_contacts WHERE org_id = ?1 AND id = ?2",
                        rusqlite::params![org, other_id],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                    )
                    .optional()
                    .map_err(StoreError::from)?;
                if let Some(row) = row {
                    absorbed_rows.push(row);
                }
            }
            for (other_first, other_last, other_created, other_updated) in absorbed_rows {
                first = first.min(other_first);
                last = last.max(other_last);
                created = created.min(other_created);
                updated = updated.max(other_updated);
            }
            let next_identity = if identity.starts_with("phone:") {
                identity
            } else if let Some(desired) = merged_identity {
                let conflict: Option<String> = conn
                    .query_row(
                        "SELECT id FROM org_contacts
                          WHERE org_id = ?1 AND identity = ?2 AND id <> ?3
                          LIMIT 1",
                        rusqlite::params![org, desired, survivor_org_id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(StoreError::from)?;
                if conflict.is_some() {
                    identity
                } else {
                    desired
                }
            } else {
                identity
            };
            let next_phone = existing_phone.or_else(|| phone.clone());
            conn.execute(
                "UPDATE org_contacts
                    SET identity = ?3, phone = ?4, first_contact_at = ?5,
                        last_contact_at = ?6, created_at = ?7, updated_at = ?8
                  WHERE org_id = ?1 AND id = ?2",
                rusqlite::params![
                    org,
                    survivor_org_id,
                    next_identity,
                    next_phone,
                    first,
                    last,
                    created,
                    updated,
                ],
            )
            .map_err(|error| StoreError::from_write("org_contacts", error))?;
        }
        for other_id in candidate_org_ids
            .iter()
            .filter(|id| **id != survivor_org_id)
        {
            conn.execute(
                "DELETE FROM org_contacts WHERE org_id = ?1 AND id = ?2",
                rusqlite::params![org, other_id],
            )
            .map_err(|error| StoreError::from_write("org_contacts", error))?;
        }
        survivor_org = Some(survivor_org_id);
    }

    for candidate in candidates {
        if candidate.id != survivor.id {
            conn.execute(
                "DELETE FROM channel_contacts WHERE org_id = ?1 AND integration_id = ?2 AND id = ?3",
                rusqlite::params![org, integration, candidate.id],
            )
            .map_err(|error| StoreError::from_write("channel_contacts", error))?;
        }
    }
    conn.execute(
        "UPDATE channel_contacts
            SET external_key = ?4, line_phone = ?5, line_phone_at = ?6, phone = ?7, alias = ?8,
                address_book_name = ?9, address_book_name_at = ?10, business_name = ?11,
                business_name_at = ?12, profile_name = ?13, profile_name_at = ?14,
                display_name = ?15, letter = ?16, sort_key = ?17, details_json = ?18,
                details_at = ?19, first_seen_at = ?20, last_seen_at = ?21,
                created_at = ?22, updated_at = ?23,
                first_contact_at = ?24, last_contact_at = ?25
          WHERE org_id = ?1 AND integration_id = ?2 AND id = ?3",
        rusqlite::params![
            org,
            integration,
            survivor.id,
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
    if let Some(org_contact_id) = survivor_org {
        refresh_org_contact(conn, &org, &org_contact_id, now)?;
    }
    Ok(())
}

fn reconcile_destination_contacts(
    conn: &Connection,
    snapshot: &OrgSnapshot,
    org_id: OrgId,
) -> TransitionOutcome<()> {
    let Some(rows) = snapshot.tables.get("channel_contacts") else {
        return Ok(());
    };
    if rows.is_empty() {
        return Ok(());
    }
    let columns = table_columns(conn, "channel_contacts")?;
    let source_origin_ids: BTreeSet<String> = snapshot
        .tables
        .get("org_contact_origins")
        .into_iter()
        .flatten()
        .filter_map(|row| row.get("id").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let org = org_id.to_string();
    for row in rows {
        let object = row_object_checked("channel_contacts", row, &columns)?;
        let source = channel_row_from_object("channel_contacts", &object)?;
        let integration = text_field("channel_contacts", "integration_id", &object, true)?
            .ok_or_else(|| {
                backup_validation("row of `channel_contacts` without the key `integration_id`")
            })?;
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM integrations WHERE org_id = ?1 AND id = ?2)",
            rusqlite::params![org, integration],
            |row| row.get(0),
        )?;
        if !exists {
            continue;
        }
        let candidates = destination_channel_candidates(conn, &org, &integration, &source)?;
        if candidates.len() > 1 {
            let now = candidates
                .iter()
                .map(|candidate| candidate.updated_at)
                .max()
                .unwrap_or(0)
                .max(source.updated_at);
            merge_destination_contacts(
                conn,
                org_id,
                &integration,
                &source,
                &candidates,
                &source_origin_ids,
                now,
            )?;
        }
    }
    Ok(())
}

fn write_channel_contact(
    conn: &Connection,
    org_id: OrgId,
    row: &Value,
    columns: &BTreeSet<String>,
) -> TransitionOutcome<bool> {
    let object = row_object_checked("channel_contacts", row, columns)?;
    let source = channel_row_from_object("channel_contacts", &object)?;
    let integration =
        text_field("channel_contacts", "integration_id", &object, true)?.ok_or_else(|| {
            backup_validation("row of `channel_contacts` without the key `integration_id`")
        })?;
    let org = org_id.to_string();
    ensure_integration_in_org(conn, &org, &integration)?;
    let existing: Option<ChannelRowData> = {
        let mut statement = conn.prepare(
            "SELECT id, external_key, line_phone, line_phone_at, phone, alias,
                    address_book_name, address_book_name_at, business_name, business_name_at,
                    profile_name, profile_name_at, display_name, letter, sort_key, details_json,
                    details_at, first_seen_at, last_seen_at, created_at, updated_at,
                    first_contact_at, last_contact_at
               FROM channel_contacts
              WHERE org_id = ?1 AND integration_id = ?2
                AND (external_key = ?3 OR external_key = ?4 OR alias = ?3 OR alias = ?4
                     OR id = ?5)
              ORDER BY CASE WHEN id = ?5 THEN 0 WHEN external_key = ?3 THEN 1
                            WHEN alias = ?3 THEN 2 ELSE 3 END
              LIMIT 1",
        )?;
        statement
            .query_row(
                rusqlite::params![
                    org,
                    integration,
                    source.external_key,
                    source.alias,
                    source.id
                ],
                channel_row_data_from_query,
            )
            .optional()
            .map_err(StoreError::from)?
    };
    let Some(destination) = existing else {
        if source.id.is_empty() {
            return Err(backup_validation(
                "row of `channel_contacts` without the key `id`",
            ));
        }
        conn.execute(
            "INSERT INTO channel_contacts
                (id, org_id, integration_id, external_key, line_phone, line_phone_at, phone,
                 alias, address_book_name, address_book_name_at, business_name,
                 business_name_at, profile_name, profile_name_at, display_name, letter, sort_key,
                 details_json, details_at, first_seen_at, last_seen_at, created_at, updated_at,
                 first_contact_at, last_contact_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                     ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25)",
            rusqlite::params![
                source.id,
                org,
                integration,
                source.external_key,
                source.line_phone,
                source.line_phone_at,
                source.phone,
                source.alias,
                source.address_book_name,
                source.address_book_name_at,
                source.business_name,
                source.business_name_at,
                source.profile_name,
                source.profile_name_at,
                source.display_name,
                source.letter,
                source.sort_key,
                source.details_json,
                source.details_at,
                source.first_seen_at,
                source.last_seen_at,
                source.created_at,
                source.updated_at,
                source.first_contact_at,
                source.last_contact_at,
            ],
        )
        .map_err(|error| StoreError::from_write("channel_contacts", error))?;
        return Ok(false);
    };
    let (address_book_name, address_book_name_at) = if saved_candidate_better(
        &source.address_book_name,
        source.address_book_name_at,
        &destination.address_book_name,
        destination.address_book_name_at,
    ) {
        (
            source.address_book_name.clone(),
            source.address_book_name_at,
        )
    } else {
        (
            destination.address_book_name.clone(),
            destination.address_book_name_at,
        )
    };
    let (business_name, business_name_at) = pick_imported(
        source.business_name.clone(),
        source.business_name_at,
        destination.business_name.clone(),
        destination.business_name_at,
    );
    let (profile_name, profile_name_at) = pick_imported(
        source.profile_name.clone(),
        source.profile_name_at,
        destination.profile_name.clone(),
        destination.profile_name_at,
    );
    let (line_phone, line_phone_at) = pick_imported(
        source.line_phone.clone(),
        source.line_phone_at,
        destination.line_phone.clone(),
        destination.line_phone_at,
    );
    let (details_json, details_at) = if source.details_json == "{}" {
        (destination.details_json.clone(), destination.details_at)
    } else if destination.details_json == "{}"
        || imported_wins(source.details_at, destination.details_at)
    {
        (source.details_json.clone(), source.details_at)
    } else {
        (destination.details_json.clone(), destination.details_at)
    };
    let phone = destination.phone.clone().or_else(|| source.phone.clone());
    let external_key = match &phone {
        Some(value) => value.clone(),
        None if !destination.external_key.is_empty() => destination.external_key.clone(),
        None => source.external_key.clone(),
    };
    let mut alias = destination.alias.clone().or_else(|| source.alias.clone());
    for candidate in [
        destination.external_key.as_str(),
        source.external_key.as_str(),
    ] {
        if candidate != external_key && Some(candidate) != phone.as_deref() && alias.is_none() {
            alias = Some(candidate.to_owned());
        }
    }
    if alias.as_deref() == Some(external_key.as_str()) || alias == phone {
        alias = None;
    }
    let display_name = channel_display_name(
        address_book_name.as_deref(),
        business_name.as_deref(),
        profile_name.as_deref(),
        phone.as_deref(),
        &external_key,
    );
    let sort_key = sort_key_for(&display_name);
    let letter = letter_for(&sort_key);
    let first_seen_at = source.first_seen_at.min(destination.first_seen_at);
    let last_seen_at = source.last_seen_at.max(destination.last_seen_at);
    let created_at = source.created_at.min(destination.created_at);
    let updated_at = source.updated_at.max(destination.updated_at);
    let (first_contact_at, last_contact_at) = merge_import_contact_dates(
        destination.first_contact_at,
        destination.last_contact_at,
        source.first_contact_at,
        source.last_contact_at,
    );
    if destination.external_key != external_key {
        conn.execute(
            "UPDATE org_contact_origins SET external_key = ?4
              WHERE org_id = ?1 AND integration_id = ?2 AND external_key = ?3",
            rusqlite::params![org, integration, destination.external_key, external_key],
        )
        .map_err(|error| StoreError::from_write("org_contact_origins", error))?;
    }
    conn.execute(
        "UPDATE channel_contacts
            SET external_key = ?4, line_phone = ?5, line_phone_at = ?6, phone = ?7, alias = ?8,
                address_book_name = ?9, address_book_name_at = ?10, business_name = ?11,
                business_name_at = ?12, profile_name = ?13, profile_name_at = ?14,
                display_name = ?15, letter = ?16, sort_key = ?17, details_json = ?18,
                details_at = ?19, first_seen_at = ?20, last_seen_at = ?21,
                created_at = ?22, updated_at = ?23,
                first_contact_at = ?24, last_contact_at = ?25
          WHERE org_id = ?1 AND integration_id = ?2 AND id = ?3",
        rusqlite::params![
            org,
            integration,
            destination.id,
            external_key,
            line_phone,
            line_phone_at,
            phone,
            alias,
            address_book_name,
            address_book_name_at,
            business_name,
            business_name_at,
            profile_name,
            profile_name_at,
            display_name,
            letter,
            sort_key,
            details_json,
            details_at,
            first_seen_at,
            last_seen_at,
            created_at,
            updated_at,
            first_contact_at,
            last_contact_at,
        ],
    )
    .map_err(|error| StoreError::from_write("channel_contacts", error))?;
    Ok(true)
}

fn write_org_contact(
    conn: &Connection,
    org_id: OrgId,
    row: &Value,
    columns: &BTreeSet<String>,
    id_map: &mut BTreeMap<String, String>,
    source_origins: &BTreeMap<String, Vec<(String, String)>>,
) -> TransitionOutcome<bool> {
    let object = row_object_checked("org_contacts", row, columns)?;
    let source_id = text_field("org_contacts", "id", &object, true)?
        .ok_or_else(|| backup_validation("row of `org_contacts` without the key `id`"))?;
    let identity = text_field("org_contacts", "identity", &object, true)?
        .ok_or_else(|| backup_validation("row of `org_contacts` without the key `identity`"))?;
    let source_phone = text_field("org_contacts", "phone", &object, false)?;
    let source_name = text_field("org_contacts", "name", &object, true)?
        .ok_or_else(|| backup_validation("row of `org_contacts` without the key `name`"))?;
    let source_first = int_field("org_contacts", "first_contact_at", &object, true)?.unwrap_or(0);
    let source_last = int_field("org_contacts", "last_contact_at", &object, true)?.unwrap_or(0);
    let source_created = int_field("org_contacts", "created_at", &object, true)?.unwrap_or(0);
    let source_updated = int_field("org_contacts", "updated_at", &object, true)?.unwrap_or(0);
    let org = org_id.to_string();
    type ExistingOrgContact = (
        String,
        String,
        Option<String>,
        String,
        String,
        String,
        i64,
        i64,
        i64,
        i64,
    );
    let find_by = |query: &str,
                   parameters: &[&dyn rusqlite::ToSql]|
     -> TransitionOutcome<Option<ExistingOrgContact>> {
        let mut statement = conn.prepare(query)?;
        statement
            .query_row(parameters, |row| {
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
                ))
            })
            .optional()
            .map_err(StoreError::from)
    };
    let mut existing = match find_by(
        "SELECT id, identity, phone, name, letter, sort_key, first_contact_at,
                last_contact_at, created_at, updated_at
           FROM org_contacts WHERE org_id = ?1 AND identity = ?2",
        &[&org, &identity],
    )? {
        Some(found) => Some(found),
        None => find_by(
            "SELECT id, identity, phone, name, letter, sort_key, first_contact_at,
                    last_contact_at, created_at, updated_at
               FROM org_contacts WHERE org_id = ?1 AND id = ?2",
            &[&org, &source_id],
        )?,
    };
    if existing.is_none() {
        for (integration, source_key) in source_origins.get(&source_id).into_iter().flatten() {
            let canonical: Option<String> = conn
                .query_row(
                    "SELECT external_key FROM channel_contacts
                      WHERE org_id = ?1 AND integration_id = ?2
                        AND (external_key = ?3 OR alias = ?3)
                      ORDER BY CASE WHEN external_key = ?3 THEN 0 ELSE 1 END
                      LIMIT 1",
                    rusqlite::params![org, integration, source_key],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            let mut candidates = Vec::new();
            if let Some(canonical) = canonical {
                candidates.push(canonical);
            }
            if !candidates.contains(source_key) {
                candidates.push(source_key.clone());
            }
            for key in candidates {
                let destination: Option<String> = conn
                    .query_row(
                        "SELECT org_contact_id FROM org_contact_origins
                          WHERE org_id = ?1 AND integration_id = ?2 AND external_key = ?3
                          LIMIT 1",
                        rusqlite::params![org, integration, key],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(StoreError::from)?;
                if let Some(destination) = destination {
                    existing = find_by(
                        "SELECT id, identity, phone, name, letter, sort_key,
                                first_contact_at, last_contact_at, created_at, updated_at
                           FROM org_contacts WHERE org_id = ?1 AND id = ?2",
                        &[&org, &destination],
                    )?;
                    if existing.is_some() {
                        break;
                    }
                }
            }
            if existing.is_some() {
                break;
            }
        }
    }
    if let Some((
        destination_id,
        destination_identity,
        phone,
        name,
        letter,
        sort_key,
        first,
        last,
        created,
        updated,
    )) = existing
    {
        id_map.insert(source_id, destination_id.clone());
        let mut merged_identity = if destination_identity.starts_with("phone:") {
            destination_identity.clone()
        } else if identity.starts_with("phone:") {
            identity
        } else {
            destination_identity.clone()
        };
        if merged_identity != destination_identity {
            let conflict: Option<String> = conn
                .query_row(
                    "SELECT id FROM org_contacts
                      WHERE org_id = ?1 AND identity = ?2 AND id <> ?3
                      LIMIT 1",
                    rusqlite::params![org, merged_identity, destination_id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            if conflict.is_some() {
                merged_identity = destination_identity;
            }
        }
        let (merged_name, merged_letter, merged_sort) = if source_updated >= updated {
            let sort = sort_key_for(&source_name);
            let letter = letter_for(&sort);
            (source_name, letter, sort)
        } else {
            (name, letter, sort_key)
        };
        conn.execute(
            "UPDATE org_contacts
                SET identity = ?3, phone = ?4, name = ?5, letter = ?6, sort_key = ?7,
                    first_contact_at = ?8, last_contact_at = ?9, created_at = ?10,
                    updated_at = ?11
              WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![
                org,
                destination_id,
                merged_identity,
                destination_phone(phone, source_phone),
                merged_name,
                merged_letter,
                merged_sort,
                first.min(source_first),
                last.max(source_last),
                created.min(source_created),
                updated.max(source_updated),
            ],
        )
        .map_err(|error| StoreError::from_write("org_contacts", error))?;
        return Ok(true);
    }
    let sort_key = sort_key_for(&source_name);
    let letter = letter_for(&sort_key);
    conn.execute(
        "INSERT INTO org_contacts
            (id, org_id, identity, phone, name, letter, sort_key,
             first_contact_at, last_contact_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        rusqlite::params![
            source_id,
            org,
            identity,
            source_phone,
            source_name,
            letter,
            sort_key,
            source_first,
            source_last,
            source_created,
            source_updated,
        ],
    )
    .map_err(|error| StoreError::from_write("org_contacts", error))?;
    id_map.insert(source_id.clone(), source_id);
    Ok(false)
}

fn destination_phone(destination: Option<String>, source: Option<String>) -> Option<String> {
    destination.or(source)
}

fn resolve_origin_external_key(
    conn: &Connection,
    org: &str,
    integration: &str,
    source_key: &str,
) -> TransitionOutcome<String> {
    let found: Option<String> = conn
        .query_row(
            "SELECT external_key FROM channel_contacts
              WHERE org_id = ?1 AND integration_id = ?2
                AND (external_key = ?3 OR alias = ?3)
              ORDER BY CASE WHEN external_key = ?3 THEN 0 ELSE 1 END
              LIMIT 1",
            rusqlite::params![org, integration, source_key],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    Ok(found.unwrap_or_else(|| source_key.to_owned()))
}

type OriginImportRow = (String, i64, i64, String, String);

fn find_origin_row(
    conn: &Connection,
    org: &str,
    contact_id: &str,
    integration: Option<&str>,
    external_key: &str,
    source_key: &str,
    source_id: &str,
) -> TransitionOutcome<Option<OriginImportRow>> {
    let query = |sql: &str, parameters: &[&dyn rusqlite::ToSql]| {
        let mut statement = conn.prepare(sql)?;
        statement
            .query_row(parameters, |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })
            .optional()
            .map_err(StoreError::from)
    };
    if let Some(integration) = integration {
        if let Some(found) = query(
            "SELECT id, first_contact_at, last_contact_at, label, kind
               FROM org_contact_origins
              WHERE org_id = ?1 AND org_contact_id = ?2 AND integration_id = ?3
                AND external_key = ?4",
            &[&org, &contact_id, &integration, &external_key],
        )? {
            return Ok(Some(found));
        }
        if let Some(found) = query(
            "SELECT id, first_contact_at, last_contact_at, label, kind
               FROM org_contact_origins
              WHERE org_id = ?1 AND org_contact_id = ?2 AND integration_id = ?3
                AND external_key = ?4
              LIMIT 1",
            &[&org, &contact_id, &integration, &source_key],
        )? {
            return Ok(Some(found));
        }
    }
    query(
        "SELECT id, first_contact_at, last_contact_at, label, kind
           FROM org_contact_origins WHERE org_id = ?1 AND id = ?2",
        &[&org, &source_id],
    )
}

fn write_org_contact_origin(
    conn: &Connection,
    org_id: OrgId,
    row: &Value,
    columns: &BTreeSet<String>,
    id_map: &BTreeMap<String, String>,
) -> TransitionOutcome<bool> {
    let object = row_object_checked("org_contact_origins", row, columns)?;
    let source_id = text_field("org_contact_origins", "id", &object, true)?
        .ok_or_else(|| backup_validation("row of `org_contact_origins` without the key `id`"))?;
    let source_contact = text_field("org_contact_origins", "org_contact_id", &object, true)?
        .ok_or_else(|| {
            backup_validation("row of `org_contact_origins` without the key `org_contact_id`")
        })?;
    let contact_id = id_map.get(&source_contact).cloned().ok_or_else(|| {
        backup_validation("the origin points to a contact that is not in the file")
    })?;
    let integration = text_field("org_contact_origins", "integration_id", &object, false)?;
    let source_key =
        text_field("org_contact_origins", "external_key", &object, true)?.ok_or_else(|| {
            backup_validation("row of `org_contact_origins` without the key `external_key`")
        })?;
    let label = text_field("org_contact_origins", "label", &object, false)?.unwrap_or_default();
    let kind = text_field("org_contact_origins", "kind", &object, false)?.unwrap_or_default();
    let first = int_field("org_contact_origins", "first_contact_at", &object, true)?.unwrap_or(0);
    let last = int_field("org_contact_origins", "last_contact_at", &object, true)?.unwrap_or(0);
    let org = org_id.to_string();
    if let Some(integration) = integration.as_deref() {
        ensure_integration_in_org(conn, &org, integration)?;
    }
    let external_key = match integration.as_deref() {
        Some(integration) => resolve_origin_external_key(conn, &org, integration, &source_key)?,
        None => source_key.clone(),
    };
    let existing = if integration.is_some() {
        find_origin_row(
            conn,
            &org,
            &contact_id,
            integration.as_deref(),
            &external_key,
            &source_key,
            &source_id,
        )?
    } else {
        find_origin_row(
            conn,
            &org,
            &contact_id,
            None,
            &external_key,
            &source_key,
            &source_id,
        )?
        .filter(|found| found.0 == source_id)
    };
    if let Some((destination_id, old_first, old_last, old_label, old_kind)) = existing {
        conn.execute(
            "UPDATE org_contact_origins
                SET org_contact_id = ?3, integration_id = ?4, external_key = ?5,
                    label = ?6, kind = ?7, first_contact_at = ?8, last_contact_at = ?9
              WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![
                org,
                destination_id,
                contact_id,
                integration,
                external_key,
                if label.is_empty() { old_label } else { label },
                if kind.is_empty() { old_kind } else { kind },
                old_first.min(first),
                old_last.max(last),
            ],
        )
        .map_err(|error| StoreError::from_write("org_contact_origins", error))?;
        return Ok(true);
    }
    let existing_by_id_for_none: Option<String> = if integration.is_none() {
        conn.query_row(
            "SELECT id FROM org_contact_origins WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![org, source_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?
    } else {
        None
    };
    if let Some(existing_id) = existing_by_id_for_none {
        conn.execute(
            "UPDATE org_contact_origins
                SET org_contact_id = ?3, integration_id = ?4, external_key = ?5,
                    label = ?6, kind = ?7, first_contact_at = ?8, last_contact_at = ?9
              WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![
                org,
                existing_id,
                contact_id,
                integration,
                external_key,
                label,
                kind,
                first,
                last,
            ],
        )
        .map_err(|error| StoreError::from_write("org_contact_origins", error))?;
        return Ok(true);
    }
    conn.execute(
        "INSERT INTO org_contact_origins
            (id, org_id, org_contact_id, integration_id, external_key, label, kind,
             first_contact_at, last_contact_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        rusqlite::params![
            source_id,
            org,
            contact_id,
            integration,
            external_key,
            label,
            kind,
            first,
            last,
        ],
    )
    .map_err(|error| StoreError::from_write("org_contact_origins", error))?;
    Ok(false)
}

fn write_sync_marks(
    conn: &Connection,
    org_id: OrgId,
    row: &Value,
    columns: &BTreeSet<String>,
) -> TransitionOutcome<bool> {
    let object = row_object("channel_contact_sync", row)?;
    for name in object.keys() {
        if !matches!(
            name.as_str(),
            "org_id" | "integration_id" | "paused" | "ignore_before"
        ) || !columns.contains(name.as_str())
        {
            return Err(unknown_column_error("channel_contact_sync", name));
        }
    }
    let integration = text_field("channel_contact_sync", "integration_id", &object, true)?
        .ok_or_else(|| {
            backup_validation("row of `channel_contact_sync` without the key `integration_id`")
        })?;
    let paused = int_field("channel_contact_sync", "paused", &object, false)?.unwrap_or(0) != 0;
    let ignore_before = int_field("channel_contact_sync", "ignore_before", &object, false)?;
    let org = org_id.to_string();
    ensure_integration_in_org(conn, &org, &integration)?;
    let existing: Option<(i64, Option<i64>)> = conn
        .query_row(
            "SELECT paused, ignore_before FROM channel_contact_sync
              WHERE org_id = ?1 AND integration_id = ?2",
            rusqlite::params![org, integration],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(StoreError::from)?;
    if let Some((destination_paused, destination_cut)) = existing {
        let merged_paused = i64::from(destination_paused != 0 || paused);
        let merged_cut = match (destination_cut, ignore_before) {
            (Some(left), Some(right)) => Some(left.max(right)),
            (Some(left), None) => Some(left),
            (None, Some(right)) => Some(right),
            (None, None) => None,
        };
        conn.execute(
            "UPDATE channel_contact_sync
                SET paused = ?3, ignore_before = ?4,
                    requested_at = CASE WHEN ?3 = 1 THEN NULL ELSE requested_at END,
                    lease_until = CASE WHEN ?3 = 1 THEN NULL ELSE lease_until END,
                    lease_owner = CASE WHEN ?3 = 1 THEN NULL ELSE lease_owner END
              WHERE org_id = ?1 AND integration_id = ?2",
            rusqlite::params![org, integration, merged_paused, merged_cut],
        )
        .map_err(|error| StoreError::from_write("channel_contact_sync", error))?;
        return Ok(true);
    }
    conn.execute(
        "INSERT INTO channel_contact_sync
            (org_id, integration_id, state, paused, ignore_before, total, hidden,
             created_at, updated_at)
         VALUES (?1, ?2, 'never', ?3, ?4, 0, 0, 0, 0)",
        rusqlite::params![org, integration, i64::from(paused), ignore_before],
    )
    .map_err(|error| StoreError::from_write("channel_contact_sync", error))?;
    Ok(false)
}

fn refresh_all_org_contacts(conn: &Connection, org_id: OrgId) -> TransitionOutcome<()> {
    let org = org_id.to_string();
    let ids: Vec<String> = {
        let mut statement =
            conn.prepare("SELECT id FROM org_contacts WHERE org_id = ?1 ORDER BY id")?;
        let rows = statement.query_map([&org], |row| row.get(0))?;
        let mut collected = Vec::new();
        for row in rows {
            collected.push(row?);
        }
        collected
    };
    for id in ids {
        refresh_org_contact(conn, &org, &id, 0)?;
    }
    Ok(())
}

fn validate_imported_integration_owners(conn: &Connection, org_id: OrgId) -> TransitionOutcome<()> {
    let org = org_id.to_string();
    let mut statement = conn.prepare(
        "SELECT agent_id, owner_actor_id, config_json
           FROM integrations
          WHERE org_id = ?1 AND owner_actor_id IS NOT NULL
          ORDER BY id",
    )?;
    let rows = statement.query_map(rusqlite::params![org], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut members = Vec::new();
    for row in rows {
        members.push(row?);
    }
    drop(statement);
    for (agent_id, owner_actor_id, config_json) in members {
        validate_stored_member_owner(conn, &org, &agent_id, &owner_actor_id, &config_json)?;
    }
    Ok(())
}

fn import_destination(
    conn: &Connection,
    snapshot: &OrgSnapshot,
    target: ImportTarget,
) -> TransitionOutcome<(OrgId, bool)> {
    let from_origin = row_org(&snapshot.org)?;
    match target {
        ImportTarget::Existing(org) => {
            if !org_exists(conn, org)? {
                return Err(DomainError::NotFound {
                    entity: "org",
                    id: org.to_string(),
                }
                .into());
            }
            Ok((org, false))
        }
        ImportTarget::Origin => {
            let exists = org_exists(conn, from_origin)?;
            Ok((from_origin, !exists))
        }
    }
}

fn row_org(row: &Value) -> TransitionOutcome<OrgId> {
    let id = row.get("id").and_then(Value::as_str).ok_or_else(|| {
        StoreError::Domain(DomainError::Validation {
            field: "org",
            reason: "the file does not carry the source org id".to_owned(),
        })
    })?;
    id.parse::<OrgId>().map_err(|_| {
        StoreError::Domain(DomainError::Validation {
            field: "org",
            reason: "the org id in the file is not a UUID v7".to_owned(),
        })
    })
}

fn org_exists(conn: &Connection, org: OrgId) -> TransitionOutcome<bool> {
    let exists: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM orgs WHERE id = ?1",
            [org.to_string()],
            |row| row.get(0),
        )
        .optional()?;
    Ok(exists.is_some())
}

fn import_updates(
    conn: &Connection,
    snapshot: &OrgSnapshot,
    target: ImportTarget,
) -> TransitionOutcome<ImportUpdates> {
    let (org_id, created_org) = import_destination(conn, snapshot, target)?;
    let mut updates = ImportUpdates::default();
    if matches!(target, ImportTarget::Origin) && !created_org {
        updates.register("orgs", &snapshot.org);
    }
    let source_identities: BTreeMap<String, String> = snapshot
        .tables
        .get("org_contacts")
        .into_iter()
        .flatten()
        .filter_map(|row| {
            Some((
                row.get("id").and_then(Value::as_str)?.to_owned(),
                row.get("identity").and_then(Value::as_str)?.to_owned(),
            ))
        })
        .collect();
    for table in ALWAYS_TABLES.iter().chain(CONVERSATION_TABLES.iter()) {
        let Some(rows) = snapshot.tables.get(table.name) else {
            continue;
        };
        for row in rows {
            if row_exists_in_file(conn, &source_identities, table, org_id, row)? {
                updates.register(table.name, row);
            }
        }
    }
    Ok(updates)
}

fn row_exists_in_file(
    conn: &Connection,
    source_identities: &BTreeMap<String, String>,
    table: &Table,
    org_id: OrgId,
    row: &Value,
) -> TransitionOutcome<bool> {
    match table.name {
        "channel_contacts" => channel_contact_exists(conn, org_id, row),
        "org_contacts" => org_contact_exists(conn, org_id, row),
        "org_contact_origins" => origin_exists(conn, source_identities, org_id, row),
        _ => {
            let object = row_object(table.name, row)?;
            let mut values = BTreeMap::new();
            for key in table.key {
                let Some(value) = object.get(*key) else {
                    return Ok(false);
                };
                values.insert((*key).to_owned(), sql_value(table.name, key, value)?);
            }
            row_exists(conn, table, &values, Some(org_id))
        }
    }
}

fn channel_contact_exists(
    conn: &Connection,
    org_id: OrgId,
    row: &Value,
) -> TransitionOutcome<bool> {
    let Some(object) = row.as_object() else {
        return Ok(false);
    };
    let (Some(integration), Some(external_key)) = (
        object.get("integration_id").and_then(Value::as_str),
        object.get("external_key").and_then(Value::as_str),
    ) else {
        return Ok(false);
    };
    let alias = object.get("alias").and_then(Value::as_str);
    let id = object.get("id").and_then(Value::as_str);
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM channel_contacts
                        WHERE org_id = ?1 AND integration_id = ?2
                          AND (external_key = ?3 OR external_key = ?4
                               OR alias = ?3 OR alias = ?4 OR id = ?5))",
        rusqlite::params![org_id.to_string(), integration, external_key, alias, id],
        |row| row.get(0),
    )?;
    Ok(exists)
}

fn org_contact_exists(conn: &Connection, org_id: OrgId, row: &Value) -> TransitionOutcome<bool> {
    let Some(identity) = row.get("identity").and_then(Value::as_str) else {
        return Ok(false);
    };
    let id = row.get("id").and_then(Value::as_str);
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM org_contacts
                        WHERE org_id = ?1 AND (identity = ?2 OR id = ?3))",
        rusqlite::params![org_id.to_string(), identity, id],
        |row| row.get(0),
    )?;
    Ok(exists)
}

fn origin_exists(
    conn: &Connection,
    source_identities: &BTreeMap<String, String>,
    org_id: OrgId,
    row: &Value,
) -> TransitionOutcome<bool> {
    let Some(object) = row.as_object() else {
        return Ok(false);
    };
    let (Some(source_contact), Some(external_key)) = (
        object.get("org_contact_id").and_then(Value::as_str),
        object.get("external_key").and_then(Value::as_str),
    ) else {
        return Ok(false);
    };
    let org = org_id.to_string();
    if let Some(identity) = source_identities.get(source_contact).map(String::as_str) {
        let destination: Option<String> = conn
            .query_row(
                "SELECT id FROM org_contacts WHERE org_id = ?1 AND identity = ?2",
                rusqlite::params![org, identity],
                |row| row.get(0),
            )
            .optional()
            .map_err(StoreError::from)?;
        let Some(destination) = destination else {
            return Ok(false);
        };
        let integration = object.get("integration_id").and_then(Value::as_str);
        if let Some(integration) = integration {
            let exists: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM org_contact_origins
                                WHERE org_id = ?1 AND org_contact_id = ?2
                                  AND integration_id = ?3 AND external_key = ?4)",
                rusqlite::params![org, destination, integration, external_key],
                |row| row.get(0),
            )?;
            if exists {
                return Ok(true);
            }
        }
        if integration.is_none()
            && let Some(source_id) = object.get("id").and_then(Value::as_str)
        {
            let exists: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM org_contact_origins WHERE org_id = ?1 AND id = ?2)",
                rusqlite::params![org, source_id],
                |row| row.get(0),
            )?;
            return Ok(exists);
        }
    }
    if let Some(source_id) = object.get("id").and_then(Value::as_str) {
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM org_contact_origins WHERE org_id = ?1 AND id = ?2)",
            rusqlite::params![org, source_id],
            |row| row.get(0),
        )?;
        if exists {
            return Ok(true);
        }
    }
    Ok(false)
}

fn row_identifier(table: &str, row: &Value) -> String {
    if table == "document_templates" {
        return row
            .get("file_id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| "(no identifier)".to_owned());
    }
    if table == "flow_revision_documents" {
        let revision = row.get("revision_id").and_then(Value::as_str);
        let component = row.get("component_id").and_then(Value::as_str);
        return match (revision, component) {
            (Some(revision), Some(component)) => format!("{revision}:{component}"),
            _ => "(no identifier)".to_owned(),
        };
    }
    if matches!(
        table,
        "channel_contacts" | "org_contacts" | "org_contact_origins"
    ) {
        return row
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| "(no identifier)".to_owned());
    }
    for field in ["slug", "name", "id"] {
        if let Some(value) = row.get(field).and_then(Value::as_str) {
            return value.to_owned();
        }
    }
    "(no identifier)".to_owned()
}

fn known_table(name: &str) -> Option<&'static Table> {
    ALWAYS_TABLES
        .iter()
        .chain(CONVERSATION_TABLES.iter())
        .find(|table| table.name == name)
}

fn natural_key_conflicts(
    conn: &Connection,
    snapshot: &OrgSnapshot,
    org_id: OrgId,
    created_org: bool,
) -> TransitionOutcome<Vec<String>> {
    let mut conflicts: Vec<String> = Vec::new();
    'outer: for table in ALWAYS_TABLES.iter().chain(CONVERSATION_TABLES.iter()) {
        if table.key != ["id"] {
            continue;
        }
        for row in snapshot.tables.get(table.name).into_iter().flatten() {
            let Some(id) = row.get("id").and_then(Value::as_str) else {
                continue;
            };
            let exists_in_other: Option<String> = conn
                .query_row(
                    &format!(
                        "SELECT org_id FROM {} WHERE id = ?1 AND org_id <> ?2",
                        table.name
                    ),
                    rusqlite::params![id, org_id.to_string()],
                    |row| row.get(0),
                )
                .optional()?;
            if exists_in_other.is_some() {
                conflicts.push(format!(
                    "`{}` {id} (the file id already exists in this instance under another org)",
                    table.name
                ));
                break 'outer;
            }
        }
    }
    for key in NATURAL_KEYS {
        let Some(rows) = snapshot.tables.get(key.table) else {
            continue;
        };
        for row in rows {
            let (Some(value), Some(id)) = (
                row.get(key.column).and_then(Value::as_str),
                row.get("id").and_then(Value::as_str),
            ) else {
                continue;
            };
            let existing: Option<String> = conn
                .query_row(
                    &format!(
                        "SELECT id FROM {} WHERE org_id = ?1 AND lower({}) = lower(?2)",
                        key.table, key.column
                    ),
                    rusqlite::params![org_id.to_string(), value],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(existing) = existing
                && existing != id
            {
                conflicts.push(format!(
                    "{} `{value}` (already exists in this org with another id)",
                    key.resource
                ));
            }
        }
    }
    if created_org && let Some(slug) = snapshot.org.get("slug").and_then(Value::as_str) {
        let existing: Option<String> = conn
            .query_row("SELECT id FROM orgs WHERE slug = ?1", [slug], |row| {
                row.get(0)
            })
            .optional()?;
        if existing.is_some() {
            conflicts.push(format!(
                "org `{slug}` (the slug already exists in this instance)"
            ));
        }
    }
    check_owner_contact_conflicts(conn, snapshot, org_id, &mut conflicts)?;
    Ok(conflicts)
}

fn check_owner_contact_conflicts(
    conn: &Connection,
    snapshot: &OrgSnapshot,
    org_id: OrgId,
    conflicts: &mut Vec<String>,
) -> TransitionOutcome<()> {
    let file_owners: BTreeMap<String, Option<String>> = snapshot
        .tables
        .get("integrations")
        .into_iter()
        .flatten()
        .filter_map(|row| {
            Some((
                row.get("id").and_then(Value::as_str)?.to_owned(),
                row.get("owner_actor_id")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned),
            ))
        })
        .collect();
    for row in snapshot
        .tables
        .get("org_contact_origins")
        .into_iter()
        .flatten()
    {
        let Some(integration) = row.get("integration_id").and_then(Value::as_str) else {
            continue;
        };
        let owner = match file_owners.get(integration) {
            Some(owner) => owner.clone(),
            None => conn
                .query_row(
                    "SELECT owner_actor_id FROM integrations WHERE org_id = ?1 AND id = ?2",
                    rusqlite::params![org_id.to_string(), integration],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?
                .flatten(),
        };
        if owner.is_some() {
            conflicts
                .push("the file carries an organization origin for a personal channel".to_owned());
            break;
        }
    }
    let org = org_id.to_string();
    for row in snapshot.tables.get("integrations").into_iter().flatten() {
        let Some(id) = row.get("id").and_then(Value::as_str) else {
            continue;
        };
        let file_owner = row
            .get("owner_actor_id")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let destination_owner: Option<Option<String>> = conn
            .query_row(
                "SELECT owner_actor_id FROM integrations WHERE org_id = ?1 AND id = ?2",
                rusqlite::params![org, id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(destination_owner) = destination_owner else {
            continue;
        };
        if destination_owner == file_owner {
            continue;
        }
        let destination_has: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM channel_contacts
                            WHERE org_id = ?1 AND integration_id = ?2)
                 OR EXISTS(SELECT 1 FROM org_contact_origins
                            WHERE org_id = ?1 AND integration_id = ?2)
                 OR EXISTS(SELECT 1 FROM channel_contact_sync
                            WHERE org_id = ?1 AND integration_id = ?2)",
            rusqlite::params![org, id],
            |row| row.get(0),
        )?;
        if destination_has {
            conflicts.push(format!(
                "channel `{id}` (the file changes its owner while contacts state exists for it)"
            ));
        }
    }
    Ok(())
}

fn check_natural_keys(
    conn: &Connection,
    snapshot: &OrgSnapshot,
    org_id: OrgId,
    created_org: bool,
) -> TransitionOutcome<()> {
    let conflicts = natural_key_conflicts(conn, snapshot, org_id, created_org)?;
    if conflicts.is_empty() {
        return Ok(());
    }
    let shown = conflicts.iter().take(5).cloned().collect::<Vec<_>>();
    let rest = conflicts.len().saturating_sub(shown.len());
    let mut reason = format!(
        "the import was refused before writing: {}",
        shown.join("; ")
    );
    if rest > 0 {
        reason.push_str(&format!("; and {rest} more"));
    }
    reason.push_str(
        ". Nothing was written: rename one of the two sides or import into an instance without these resources",
    );
    Err(StoreError::Domain(DomainError::Validation {
        field: "backup",
        reason,
    }))
}

fn write_org(conn: &Connection, row: &Value, org_id: OrgId) -> TransitionOutcome<()> {
    let table = Table {
        name: "orgs",
        key: &["id"],
    };
    let object = row_object(table.name, row)?;
    let columns = table_columns(conn, table.name)?;
    write_object(conn, &table, &object, Some(org_id), &columns)?;
    Ok(())
}

fn derive_legacy_personal_owner(
    conn: &Connection,
    org_id: OrgId,
    row: &Value,
) -> TransitionOutcome<()> {
    let Some(id) = row.get("id").and_then(Value::as_str) else {
        return Ok(());
    };
    conn.execute(
        "UPDATE conversations
            SET personal_owner_id = (
                SELECT i.owner_actor_id
                  FROM integrations i
                 WHERE i.org_id = conversations.org_id
                   AND i.id = conversations.integration_id
            )
          WHERE org_id = ?1 AND id = ?2
            AND personal_owner_id IS NULL
            AND integration_id IS NOT NULL",
        rusqlite::params![org_id.to_string(), id],
    )
    .map_err(StoreError::from)?;
    Ok(())
}

fn write_row(
    conn: &Connection,
    table: &Table,
    org_id: OrgId,
    row: &Value,
    columns: &BTreeSet<String>,
) -> TransitionOutcome<bool> {
    let mut object = row_object(table.name, row)?;
    if table.name == "integrations" {
        object.remove("has_secret");
        object.remove("secret_fields");
    }
    object.insert("org_id".to_owned(), Value::String(org_id.to_string()));
    if table.name == "file_library" || table.name == "attachments" {
        let state = object
            .get("media_state")
            .and_then(Value::as_str)
            .unwrap_or("ready");
        let blobless = table.name == "attachments" && matches!(state, "pending" | "failed");
        let sha = object
            .get("sha256")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        if sha.is_empty() {
            if blobless {
                object.insert("sha256".to_owned(), Value::String(String::new()));
                object.insert("blob_path".to_owned(), Value::String(String::new()));
            } else {
                return Err(StoreError::Domain(DomainError::Validation {
                    field: "backup",
                    reason: format!("row of `{}` without sha256", table.name),
                }));
            }
        } else {
            object.insert("sha256".to_owned(), Value::String(sha.clone()));
            object.insert(
                "blob_path".to_owned(),
                Value::String(format!("{org_id}/{sha}")),
            );
        }
    }
    if table.name == "cases"
        && let Some(conversation) = object.get("conversation_id").and_then(Value::as_str)
    {
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM conversations WHERE org_id = ?1 AND id = ?2)",
            rusqlite::params![org_id.to_string(), conversation],
            |row| row.get(0),
        )?;
        if !exists {
            return Err(StoreError::Domain(DomainError::Validation {
                field: "backup",
                reason: "the case conversation does not belong to the target organization"
                    .to_owned(),
            }));
        }
    }
    if table.name == "flow_revisions" {
        let id = object.get("id").and_then(Value::as_str).unwrap_or("");
        let mut query =
            conn.prepare("SELECT * FROM flow_revisions WHERE org_id = ?1 AND id = ?2")?;
        let names = column_names(&query);
        let mut rows = query.query(rusqlite::params![org_id.to_string(), id])?;
        if let Some(row) = rows.next()? {
            let existing = row_json(table.name, &names, row)?;
            if existing == Value::Object(object.clone()) {
                return Ok(true);
            }
            return Err(StoreError::Domain(DomainError::Validation {
                field: "backup",
                reason: "an existing published revision is immutable and differs from the file"
                    .to_owned(),
            }));
        }
    }
    if table.name == "message_replies" {
        complete_message_reply_row(&mut object);
        validate_message_reply_row(&object)?;
    }
    write_object(conn, table, &object, Some(org_id), columns)
}

fn complete_message_reply_row(object: &mut Map<String, Value>) {
    for column in [
        "quoted_message_id",
        "integration_id",
        "chat_key",
        "quoted_external_id",
        "author_id",
        "author_name",
        "duration_ms",
        "file_name",
        "mime",
        "thumb_mime",
        "thumb_data",
        "delivery",
    ] {
        if !object.contains_key(column) {
            object.insert(column.to_owned(), Value::Null);
        }
    }
}

fn validate_imported_message_replies(conn: &Connection, org_id: OrgId) -> TransitionOutcome<()> {
    let invalid: bool = conn.query_row(
        "SELECT EXISTS(
            SELECT 1
              FROM message_replies r
              LEFT JOIN messages own
                ON own.org_id = r.org_id AND own.id = r.message_id
              LEFT JOIN messages quoted
                ON quoted.org_id = r.org_id AND quoted.id = r.quoted_message_id
             WHERE r.org_id = ?1
               AND (
                   own.id IS NULL
                   OR own.conversation_id <> r.conversation_id
                   OR (r.quoted_message_id IS NOT NULL AND (
                         quoted.id IS NULL
                         OR quoted.conversation_id <> r.conversation_id
                   ))
                   OR (r.scope <> 'conversation' AND r.quoted_message_id IS NOT NULL)
               )
         )",
        rusqlite::params![org_id.to_string()],
        |row| row.get(0),
    )?;
    if invalid {
        return Err(backup_validation(
            "one or more message replies do not belong to the target organization and conversation",
        ));
    }
    Ok(())
}

fn validate_message_reply_row(object: &Map<String, Value>) -> TransitionOutcome<()> {
    const TABLE: &str = "message_replies";
    let _message_id = text_field(TABLE, "message_id", object, true)?;
    let _conversation_id = text_field(TABLE, "conversation_id", object, true)?;
    let scope = text_field(TABLE, "scope", object, true)?.unwrap_or_default();
    let author_kind = text_field(TABLE, "author_kind", object, true)?.unwrap_or_default();
    let kind = text_field(TABLE, "kind", object, true)?.unwrap_or_default();
    let text = text_field(TABLE, "text", object, true)?.unwrap_or_default();
    let _created_at = int_field(TABLE, "created_at", object, true)?;
    if !matches!(scope.as_str(), "conversation" | "chat" | "elsewhere") {
        return Err(backup_validation("the reply row carries an unknown scope"));
    }
    if crate::repos::replies::ReplyAuthorKind::from_text(&author_kind).is_err() {
        return Err(backup_validation(
            "the reply row carries an unknown author kind",
        ));
    }
    if crate::repos::replies::ReplyKind::from_text(&kind).is_err() {
        return Err(backup_validation("the reply row carries an unknown kind"));
    }
    if let Some(delivery) = text_field(TABLE, "delivery", object, false)?
        && crate::repos::replies::ReplyDelivery::from_text(&delivery).is_err()
    {
        return Err(backup_validation(
            "the reply row carries an unknown delivery state",
        ));
    }
    if text.chars().count() > crate::repos::replies::LIMIT_REPLY_TEXT_CHARS {
        return Err(backup_validation(
            "the reply text is above the characters limit",
        ));
    }
    if let Some(duration_ms) = int_field(TABLE, "duration_ms", object, false)?
        && duration_ms < 0
    {
        return Err(backup_validation("the reply duration cannot be negative"));
    }
    if let Some(protected) = int_field(TABLE, "protected", object, true)?
        && !matches!(protected, 0 | 1)
    {
        return Err(backup_validation("the reply protected flag must be 0 or 1"));
    }
    let _quoted_message_id = text_field(TABLE, "quoted_message_id", object, false)?;
    let thumb_mime = text_field(TABLE, "thumb_mime", object, false)?;
    let thumb_data = text_field(TABLE, "thumb_data", object, false)?;
    match (thumb_mime, thumb_data) {
        (None, None) => {}
        (Some(mime), Some(data)) => {
            let thumbnail = crate::repos::replies::ReplyThumbnail { mime, data };
            if !crate::repos::replies::thumbnail_is_valid(&thumbnail) {
                return Err(backup_validation(
                    "the reply thumbnail is invalid or above the limit",
                ));
            }
        }
        _ => {
            return Err(backup_validation(
                "the reply thumbnail must carry both mime and data",
            ));
        }
    }
    Ok(())
}

fn row_object(table: &str, row: &Value) -> TransitionOutcome<Map<String, Value>> {
    row.as_object().cloned().ok_or_else(|| {
        StoreError::Domain(DomainError::Validation {
            field: "backup",
            reason: format!("a row of `{table}` in the file is not a JSON object"),
        })
    })
}

fn write_object(
    conn: &Connection,
    table: &Table,
    object: &Map<String, Value>,
    scope: Option<OrgId>,
    columns: &BTreeSet<String>,
) -> TransitionOutcome<bool> {
    let scope = match table.name {
        "orgs" => None,
        _ => Some(scope.ok_or_else(|| {
            StoreError::Internal(format!("table `{}` without an org scope", table.name))
        })?),
    };
    let mut values: BTreeMap<String, SqlValue> = BTreeMap::new();
    for (name, value) in object {
        if !columns.contains(name.as_str()) {
            return Err(StoreError::Domain(DomainError::Validation {
                field: "backup",
                reason: format!(
                    "the file carries column `{name}` in `{}`, which does not exist in this version of the \
                     schema (file from a newer version?)",
                    table.name
                ),
            }));
        }
        values.insert(name.clone(), sql_value(table.name, name, value)?);
    }
    for key in table.key {
        if !values.contains_key(*key) {
            return Err(StoreError::Domain(DomainError::Validation {
                field: "backup",
                reason: format!("row of `{}` without the key `{key}`", table.name),
            }));
        }
    }

    let keys: BTreeSet<&str> = table.key.iter().copied().collect();
    if row_exists(conn, table, &values, scope)? {
        update_row(conn, table, &values, &keys, scope)?;
        Ok(true)
    } else {
        insert_row(conn, table, &values)?;
        Ok(false)
    }
}

fn sql_value(table: &str, column: &str, value: &Value) -> TransitionOutcome<SqlValue> {
    Ok(match value {
        Value::Null => SqlValue::Null,
        Value::Bool(boolean) => SqlValue::Integer(i64::from(*boolean)),
        Value::Number(number) => {
            if let Some(integer) = number.as_i64() {
                SqlValue::Integer(integer)
            } else if let Some(real) = number.as_f64() {
                SqlValue::Real(real)
            } else {
                return Err(StoreError::Domain(DomainError::Validation {
                    field: "backup",
                    reason: format!("the value of `{table}.{column}` is not a valid number"),
                }));
            }
        }
        Value::String(text) => SqlValue::Text(text.clone()),
        Value::Array(_) | Value::Object(_) => {
            return Err(StoreError::Domain(DomainError::Validation {
                field: "backup",
                reason: format!(
                    "the value of `{table}.{column}` is an object or list; the database expects a simple \
                     value"
                ),
            }));
        }
    })
}

fn table_columns(conn: &Connection, table: &str) -> TransitionOutcome<BTreeSet<String>> {
    let mut query = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let mut rows = query.query([])?;
    let mut names = BTreeSet::new();
    while let Some(row) = rows.next()? {
        let name: String = row.get(1)?;
        names.insert(name);
    }
    Ok(names)
}

fn row_exists(
    conn: &Connection,
    table: &Table,
    values: &BTreeMap<String, SqlValue>,
    scope: Option<OrgId>,
) -> TransitionOutcome<bool> {
    let (filter, parameters) = key_filter(table, values, scope, 0);
    let exists: Option<i64> = conn
        .query_row(
            &format!("SELECT 1 FROM {} WHERE {filter}", table.name),
            params_from_iter(parameters),
            |row| row.get(0),
        )
        .optional()?;
    Ok(exists.is_some())
}

fn key_filter(
    table: &Table,
    values: &BTreeMap<String, SqlValue>,
    scope: Option<OrgId>,
    start_of: usize,
) -> (String, Vec<SqlValue>) {
    let mut filter = Vec::new();
    let mut parameters = Vec::new();
    let mut position = start_of;
    if let Some(org) = scope {
        position += 1;
        filter.push(format!("org_id = ?{position}"));
        parameters.push(SqlValue::Text(org.to_string()));
    }
    for key in table.key {
        position += 1;
        filter.push(format!("{} = ?{position}", quoted(key)));
        parameters.push(values.get(*key).cloned().unwrap_or(SqlValue::Null));
    }
    (filter.join(" AND "), parameters)
}

fn quoted(identifier: &str) -> String {
    format!("\"{}\"", identifier.replace('"', "\"\""))
}

fn insert_row(
    conn: &Connection,
    table: &Table,
    values: &BTreeMap<String, SqlValue>,
) -> TransitionOutcome<()> {
    let columns: Vec<String> = values.keys().map(|name| quoted(name)).collect();
    let markers: Vec<String> = (1..=columns.len()).map(|i| format!("?{i}")).collect();
    let sql = format!(
        "INSERT INTO {} ({}) VALUES ({})",
        table.name,
        columns.join(", "),
        markers.join(", ")
    );
    let parameters: Vec<SqlValue> = values.values().cloned().collect();
    conn.execute(&sql, params_from_iter(parameters))
        .map_err(|error| StoreError::from_write(table.name, error))?;
    Ok(())
}

fn update_row(
    conn: &Connection,
    table: &Table,
    values: &BTreeMap<String, SqlValue>,
    keys: &BTreeSet<&str>,
    scope: Option<OrgId>,
) -> TransitionOutcome<()> {
    let mut definitions = Vec::new();
    let mut parameters: Vec<SqlValue> = Vec::new();
    let mut position = 0;
    for (name, value) in values {
        if keys.contains(name.as_str()) || name == "org_id" {
            continue;
        }
        position += 1;
        definitions.push(format!("{} = ?{position}", quoted(name)));
        parameters.push(value.clone());
    }
    if definitions.is_empty() {
        return Ok(());
    }
    let (filter, filter_parameters) = key_filter(table, values, scope, position);
    parameters.extend(filter_parameters);
    let sql = format!(
        "UPDATE {} SET {} WHERE {filter}",
        table.name,
        definitions.join(", ")
    );
    conn.execute(&sql, params_from_iter(parameters))
        .map_err(|error| StoreError::from_write(table.name, error))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NewAgent, NewCategory, NewOrg, Page};

    fn database() -> Store {
        let folder = std::env::temp_dir().join(format!(
            "poph-backup-store-{}",
            uuid::Uuid::now_v7().simple()
        ));
        Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the database")
    }

    fn org_with_data(store: &Store, slug: &str) -> OrgId {
        let org = store
            .orgs()
            .create(NewOrg {
                name: format!("Org {slug}"),
                slug: slug.to_owned(),
                config_json: "{\"retencao\":{\"dias\":7}}".to_owned(),
            })
            .expect("creates the org")
            .id;
        store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Bia".to_owned(),
                    slug: "bia".to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent");
        store
            .categories()
            .create(
                org,
                NewCategory {
                    name: "Pests".to_owned(),
                    description: "urban".to_owned(),
                },
            )
            .expect("creates the category");
        org
    }

    #[test]
    fn snapshot_carries_org_and_no_other_org() {
        let store = database();
        let org_a = org_with_data(&store, "org-a");
        let org_b = org_with_data(&store, "org-b");
        let snapshot = store.org_snapshot(org_a, true).expect("snapshot");
        assert_eq!(snapshot.org["id"], Value::String(org_a.to_string()));
        assert_eq!(snapshot.tables["agents"].len(), 1);
        assert_eq!(snapshot.tables["product_categories"].len(), 1);
        for rows in snapshot.tables.values() {
            for row in rows {
                assert_eq!(row["org_id"], Value::String(org_a.to_string()));
            }
        }
        let without_conversations = store.org_snapshot(org_a, false).expect("snapshot");
        assert!(!without_conversations.tables.contains_key("conversations"));
        assert!(snapshot.tables.contains_key("conversations"));
        let _ = org_b;
    }

    #[test]
    fn importing_twice_does_not_duplicate() {
        let store = database();
        let origin = org_with_data(&store, "source");
        let snapshot = store.org_snapshot(origin, true).expect("snapshot");
        let first = store
            .import_snapshot(snapshot.clone(), ImportTarget::Origin)
            .expect("first import");
        assert_eq!(first.secrets_to_reenter, 0);
        assert!(!first.created_org);
        let second = store
            .import_snapshot(snapshot, ImportTarget::Origin)
            .expect("second import");
        assert!(second.tables.values().all(|t| t.inserted == 0));
        assert_eq!(second.total(), first.total());
        let agents = store.agents().list(origin, Page::default()).unwrap();
        assert_eq!(agents.len(), 1);
    }

    #[test]
    fn import_into_clean_instance_creates_org_and_preserves_ids() {
        let origin = database();
        let org = org_with_data(&origin, "source");
        let agent = origin.agents().list(org, Page::default()).unwrap()[0].id;
        let snapshot = origin.org_snapshot(org, true).expect("snapshot");

        let target = database();
        let report = target
            .import_snapshot(snapshot, ImportTarget::Origin)
            .expect("imports");
        assert!(report.created_org);
        assert_eq!(report.org, org);
        let imported_agent = target.agents().get(org, agent).expect("agent");
        assert_eq!(imported_agent.slug, "bia");
        let imported_org = target.orgs().get(org).expect("org");
        assert_eq!(imported_org.config_json, "{\"retencao\":{\"dias\":7}}");
    }

    #[test]
    fn import_into_existing_org_does_not_touch_the_org_row() {
        let origin = database();
        let org_origin = org_with_data(&origin, "source");
        let snapshot = origin.org_snapshot(org_origin, true).expect("snapshot");

        let destination = database();
        let target = destination
            .orgs()
            .create(NewOrg {
                name: "Target".to_owned(),
                slug: "target".to_owned(),
                config_json: "{}".to_owned(),
            })
            .expect("creates the target org")
            .id;
        let report = destination
            .import_snapshot(snapshot, ImportTarget::Existing(target))
            .expect("imports");
        assert!(!report.created_org);
        assert_eq!(report.org, target);
        let target_org = destination.orgs().get(target).expect("target org");
        assert_eq!(target_org.name, "Target");
        assert_eq!(target_org.slug, "target");
    }

    fn conversation_with_name(store: &Store, org: OrgId, name: &str) -> crate::Conversation {
        let agent = store.agents().list(org, Page::default()).unwrap()[0].id;
        let conversation = store
            .conversations()
            .create(
                org,
                crate::NewConversation {
                    agent_id: agent,
                    integration_id: None,
                    channel: "whatsapp".to_owned(),
                    external_peer: Some("5511999990000".to_owned()),
                    target_department: None,
                },
            )
            .expect("creates the conversation");
        store
            .conversations()
            .set_customer_name(org, conversation.id, name)
            .expect("records the client name");
        conversation
    }

    #[test]
    fn backup_of_flows_records_and_revisions_preserves_state() {
        let origin = database();
        let org = org_with_data(&origin, "source");
        let conversation = conversation_with_name(&origin, org, "Fictional customer");
        let agent = origin.agents().list(org, Page::default()).unwrap()[0].id;
        let case = origin.org_snapshot(org, true).unwrap().tables["cases"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        origin.write(move |conn| {
            let org = org.to_string();
            let agent = agent.to_string();
            for (id, slug, current) in [("flow-a", "first", 2), ("flow-b", "second", 1)] {
                conn.execute("INSERT INTO flows (id, org_id, slug, name, current_revision) VALUES (?1, ?2, ?3, ?3, ?4)", rusqlite::params![id, org, slug, current])?;
                conn.execute("INSERT INTO agent_flows (org_id, agent_id, flow_id, released_at) VALUES (?1, ?2, ?3, 1)", rusqlite::params![org, agent, id])?;
            }
            for (id, flow, number) in [("rev-a1", "flow-a", 1), ("rev-a2", "flow-a", 2), ("rev-b1", "flow-b", 1)] {
                conn.execute("INSERT INTO flow_revisions (id, org_id, flow_id, number, source, source_sha256, definition_json, published_at, published_by) VALUES (?1, ?2, ?3, ?4, 'source', 'hash', '{}', 1, 'cli')", rusqlite::params![id, org, flow, number])?;
            }
            conn.execute("INSERT INTO flow_executions (id, org_id, case_id, flow_id, revision_id, current_node, started_at) VALUES ('exec', ?1, ?2, 'flow-a', 'rev-a1', 'step', 1)", rusqlite::params![org, case])?;
            conn.execute("INSERT INTO flow_execution_steps (id, org_id, execution_id, node_id, [order], entered_at) VALUES ('step', ?1, 'exec', 'step', 1, 1)", [&org])?;
            conn.execute("INSERT INTO flow_effects (id, org_id, case_id, execution_id, key, kind, created_at) VALUES ('effect', ?1, ?2, 'exec', 'one', 'message_to_customer', 1)", rusqlite::params![org, case])?;
            Ok(())
        }).unwrap();
        let snapshot = origin.org_snapshot(org, true).unwrap();
        assert_eq!(snapshot.tables["flows"].len(), 2);
        assert_eq!(snapshot.tables["flow_revisions"].len(), 3);
        assert_eq!(snapshot.tables["agent_flows"].len(), 2);
        for name in [
            "cases",
            "case_events",
            "flow_executions",
            "flow_execution_steps",
            "flow_effects",
        ] {
            assert!(!snapshot.tables[name].is_empty(), "{name}");
        }
        assert_eq!(
            snapshot.tables["cases"][0]["conversation_id"],
            conversation.id.to_string()
        );
        let target = database();
        target
            .import_protected_snapshot(snapshot.clone(), ImportTarget::Origin, false)
            .unwrap()
            .unwrap();
        assert_eq!(
            target.org_snapshot(org, true).unwrap().tables,
            snapshot.tables
        );
        assert!(
            target
                .import_protected_snapshot(snapshot.clone(), ImportTarget::Origin, false)
                .unwrap()
                .is_err()
        );
        target
            .import_protected_snapshot(snapshot.clone(), ImportTarget::Origin, true)
            .unwrap()
            .unwrap();
        let mut adulterado = snapshot.clone();
        adulterado.tables.get_mut("flow_revisions").unwrap()[0]["source"] = Value::from("altered");
        assert!(
            target
                .import_protected_snapshot(adulterado, ImportTarget::Origin, true)
                .is_err()
        );
        assert_eq!(
            target.org_snapshot(org, true).unwrap().tables,
            snapshot.tables
        );
        let mut incompleto = snapshot.clone();
        incompleto.tables.get_mut("cases").unwrap().clear();
        let incomplete_database = database();
        assert!(
            incomplete_database
                .import_snapshot(incompleto, ImportTarget::Origin)
                .is_err()
        );
        assert!(incomplete_database.orgs().get(org).is_err());
        let without = origin.org_snapshot(org, false).unwrap();
        assert!(!without.tables.contains_key("cases"));
        let empty = database();
        empty
            .import_snapshot(without, ImportTarget::Origin)
            .unwrap();
        assert!(empty.org_snapshot(org, true).unwrap().tables["cases"].is_empty());
        let mut old = snapshot.clone();
        for name in [
            "flows",
            "flow_revisions",
            "agent_flows",
            "cases",
            "case_events",
            "flow_executions",
            "flow_execution_steps",
            "flow_effects",
        ] {
            old.tables.remove(name);
        }
        let document =
            crate::backup_document::document(&old, true, 0, &BTreeMap::new(), 0, 0, &|_| None);
        let mut document = document;
        document["format_version"] = Value::from(1);
        let old = crate::backup_document::document_snapshot(&document).unwrap();
        let old_target = database();
        old_target
            .import_snapshot(old, ImportTarget::Origin)
            .unwrap();
        let cases = old_target
            .org_snapshot(org, true)
            .unwrap()
            .tables
            .remove("cases")
            .unwrap();
        assert_eq!(cases.len(), 1);
        assert_eq!(cases[0]["conversation_id"], conversation.id.to_string());
    }

    #[test]
    fn backup_with_conversations_carries_the_customer_name() {
        let origin = database();
        let org = org_with_data(&origin, "source");
        let conversation = conversation_with_name(&origin, org, "Ana Customer");
        let snapshot = origin.org_snapshot(org, true).expect("snapshot");
        assert_eq!(
            snapshot.tables["conversations"][0]["client_name"],
            Value::String("Ana Customer".to_owned())
        );

        let target = database();
        target
            .import_snapshot(snapshot, ImportTarget::Origin)
            .expect("imports");
        let imported = target
            .conversations()
            .get(org, conversation.id)
            .expect("imported conversation");
        assert_eq!(imported.customer_name.as_deref(), Some("Ana Customer"));
    }

    #[test]
    fn old_backup_without_the_column_imports_and_leaves_the_name_null() {
        let origin = database();
        let org = org_with_data(&origin, "source");
        let conversation = conversation_with_name(&origin, org, "Ana Customer");
        let mut snapshot = origin.org_snapshot(org, true).expect("snapshot");
        for row in snapshot
            .tables
            .get_mut("conversations")
            .expect("conversations")
        {
            row.as_object_mut().expect("object").remove("client_name");
        }

        let target = database();
        target
            .import_snapshot(snapshot, ImportTarget::Origin)
            .expect("imports the old backup");
        let imported = target
            .conversations()
            .get(org, conversation.id)
            .expect("imported conversation");
        assert_eq!(imported.customer_name, None);
    }

    #[test]
    fn old_backup_does_not_erase_the_name_already_stored_at_the_target() {
        let origin = database();
        let org = org_with_data(&origin, "source");
        let conversation = conversation_with_name(&origin, org, "Ana Customer");
        let new_snapshot = origin.org_snapshot(org, true).expect("snapshot");
        let mut old_snapshot = new_snapshot.clone();
        for row in old_snapshot
            .tables
            .get_mut("conversations")
            .expect("conversations")
        {
            row.as_object_mut().expect("object").remove("client_name");
        }

        let target = database();
        target
            .import_snapshot(new_snapshot, ImportTarget::Origin)
            .expect("first import, with the name");
        target
            .import_snapshot(old_snapshot, ImportTarget::Origin)
            .expect("reimports the old backup");
        let after = target
            .conversations()
            .get(org, conversation.id)
            .expect("conversation");
        assert_eq!(
            after.customer_name.as_deref(),
            Some("Ana Customer"),
            "a column the file does not carry stays as it was"
        );
    }

    #[test]
    fn slug_conflict_with_different_id_is_rejected_without_writing() {
        let origin = database();
        let org_origin = org_with_data(&origin, "source");
        let snapshot = origin.org_snapshot(org_origin, true).expect("snapshot");

        let destination = database();
        let target = destination
            .orgs()
            .create(NewOrg {
                name: "Target".to_owned(),
                slug: "target".to_owned(),
                config_json: "{}".to_owned(),
            })
            .expect("creates the target org")
            .id;
        destination
            .agents()
            .create(
                target,
                NewAgent {
                    name: "Other Bia".to_owned(),
                    slug: "bia".to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the conflicting agent");
        let error = destination
            .import_snapshot(snapshot, ImportTarget::Existing(target))
            .expect_err("should refuse");
        assert!(error.to_string().contains("agent `bia`"), "{error}");
        assert_eq!(
            destination
                .categories()
                .list(target, Page::default())
                .unwrap()
                .len(),
            0
        );
    }

    #[test]
    fn import_conflicts_are_reported_without_writing() {
        let origin = database();
        let org_origin = org_with_data(&origin, "source");
        let snapshot = origin.org_snapshot(org_origin, false).expect("snapshot");

        let clean = database();
        assert!(
            clean
                .check_import_conflicts(&snapshot, ImportTarget::Origin)
                .expect("checks")
                .is_empty()
        );

        let destination = database();
        let target = destination
            .orgs()
            .create(NewOrg {
                name: "Target".to_owned(),
                slug: "target".to_owned(),
                config_json: "{}".to_owned(),
            })
            .expect("creates the target org")
            .id;
        destination
            .agents()
            .create(
                target,
                NewAgent {
                    name: "Other Bia".to_owned(),
                    slug: "bia".to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the conflicting agent");
        let conflicts = destination
            .check_import_conflicts(&snapshot, ImportTarget::Existing(target))
            .expect("checks");
        assert_eq!(conflicts.len(), 1, "{conflicts:?}");
        assert!(conflicts[0].contains("agent `bia`"), "{conflicts:?}");
        assert_eq!(
            destination
                .categories()
                .list(target, Page::default())
                .unwrap()
                .len(),
            0
        );
    }

    #[test]
    fn update_check_reports_what_would_be_overwritten_without_writing() {
        let origin = database();
        let org_origin = org_with_data(&origin, "source");
        let snapshot = origin.org_snapshot(org_origin, true).expect("snapshot");
        let file_rows: u64 = snapshot.tables.values().map(|l| l.len() as u64).sum();

        let clean = database();
        let empty = clean
            .check_import_updates(&snapshot, ImportTarget::Origin)
            .expect("checks");
        assert!(empty.empty(), "{empty:?}");
        assert_eq!(empty.total, 0);
        assert!(empty.examples.is_empty());
        assert!(
            clean.orgs().get(org_origin).is_err(),
            "the check is a read: it cannot create the org"
        );

        let same = database();
        same.import_snapshot(snapshot.clone(), ImportTarget::Origin)
            .expect("first import");
        let updates = same
            .check_import_updates(&snapshot, ImportTarget::Origin)
            .expect("checks");
        assert!(!updates.empty());
        assert_eq!(updates.total, file_rows + 1, "{updates:?}");
        assert_eq!(updates.tables.get("agents"), Some(&1));
        assert_eq!(updates.tables.get("orgs"), Some(&1));
        assert!(
            updates
                .examples
                .iter()
                .any(|example| example == "agents: bia"),
            "readable example with slug: {:?}",
            updates.examples
        );
        assert!(updates.examples.len() <= MAX_UPDATE_EXAMPLES);
        assert!(
            updates.summary().contains("agents 1"),
            "{}",
            updates.summary()
        );
        let after = same.org_snapshot(org_origin, true).expect("snapshot");
        assert_eq!(after.tables["agents"], snapshot.tables["agents"]);

        let destination = database();
        let target = destination
            .orgs()
            .create(NewOrg {
                name: "Target".to_owned(),
                slug: "target".to_owned(),
                config_json: "{}".to_owned(),
            })
            .expect("creates the target org")
            .id;
        assert!(
            destination
                .check_import_updates(&snapshot, ImportTarget::Existing(target))
                .expect("checks")
                .empty(),
            "target org empty: the import only inserts"
        );
        destination
            .import_snapshot(snapshot.clone(), ImportTarget::Existing(target))
            .expect("imports");
        let in_target_org = destination
            .check_import_updates(&snapshot, ImportTarget::Existing(target))
            .expect("checks");
        assert_eq!(in_target_org.total, file_rows);
        assert!(
            !in_target_org.tables.contains_key("orgs"),
            "the Existing path does not write to orgs"
        );
    }

    #[test]
    fn unknown_column_is_rejected() {
        let store = database();
        let org = org_with_data(&store, "source");
        let mut snapshot = store.org_snapshot(org, false).expect("snapshot");
        snapshot.tables.get_mut("agents").unwrap()[0]
            .as_object_mut()
            .unwrap()
            .insert("column_from_the_future".to_owned(), Value::from(1));
        let error = store
            .import_snapshot(snapshot, ImportTarget::Origin)
            .expect_err("should refuse");
        assert!(
            error.to_string().contains("column_from_the_future"),
            "{error}"
        );
    }
}
