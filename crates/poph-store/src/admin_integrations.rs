use crate::{
    Store,
    error::{StoreError, TransitionOutcome},
    model::Page,
    repos::{RESERVED_AGENT_SLUGS, column_id, ensure_no_assistant_anchor},
};
use poph_types::{AgentId, DepartmentId, DomainError, IntegrationId, OrgId};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;

pub const WHATSAPP_PHONE_FIELD: &str = "phone";
const WHATSAPP_KIND: &str = "whatsapp";
const WHATSAPP_INSTANCE_FIELD: &str = "evolution_instance_name";

fn effective_instance_for(
    configuration: &Value,
    declared: Option<&str>,
    integration: &str,
) -> String {
    if let Some(name) = configuration
        .get(WHATSAPP_INSTANCE_FIELD)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
    {
        return name.to_owned();
    }
    if let Some(name) = declared.map(str::trim).filter(|name| !name.is_empty()) {
        return name.to_owned();
    }
    format!("poph-{}", integration.replace('-', "").to_lowercase())
}

fn canonical_kind(kind: &str) -> String {
    let trimmed = kind.trim();
    if trimmed.eq_ignore_ascii_case(WHATSAPP_KIND) {
        WHATSAPP_KIND.to_owned()
    } else {
        trimmed.to_owned()
    }
}

const COLUMNS: &str = "i.id, i.agent_id, i.kind, i.status, i.connection_state, i.version, i.secrets_enc IS NOT NULL, i.config_json, a.slug NOT IN (?3, ?4), i.secrets_enc";
const SOURCE: &str =
    "FROM integrations i JOIN agents a ON a.org_id = i.org_id AND a.id = i.agent_id";
const SCOPE: &str = "i.org_id = ?1 AND (?2 IS NULL OR i.agent_id = ?2)";

#[derive(Debug, Default)]
pub struct IntegrationChange<'a> {
    pub version: u64,
    pub status: Option<&'a str>,
    pub state: Option<&'a str>,
    pub configuration: Option<&'a Value>,
    pub secrets: Option<Option<&'a [u8]>>,
}

pub struct AdminIntegration {
    pub id: String,
    pub agent_id: AgentId,
    pub kind: String,
    pub status: String,
    pub connection_state: String,
    pub version: u64,
    pub has_assistant: bool,
    pub has_secret: bool,
    pub configuration: Value,
    pub encrypted_secrets: Option<Vec<u8>>,
}

impl std::fmt::Debug for AdminIntegration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AdminIntegration")
            .field("id", &self.id)
            .field("agent_id", &self.agent_id)
            .field("kind", &self.kind)
            .field("status", &self.status)
            .field("connection_state", &self.connection_state)
            .field("version", &self.version)
            .field("has_assistant", &self.has_assistant)
            .field("has_secret", &self.has_secret)
            .field("configuration", &self.configuration)
            .field(
                "encrypted_secrets",
                &self.encrypted_secrets.as_ref().map(|_| "…"),
            )
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct WhatsAppIntegration {
    pub org_id: OrgId,
    pub id: IntegrationId,
    pub agent_id: AgentId,
    pub status: String,
    pub config_json: Value,
}

fn whatsapp_row(r: &Row<'_>) -> TransitionOutcome<WhatsAppIntegration> {
    let org_id: String = r.get(0)?;
    let id: String = r.get(1)?;
    let agent_id: String = r.get(2)?;
    let status: String = r.get(3)?;
    let configuration: String = r.get(4)?;
    Ok(WhatsAppIntegration {
        org_id: org_id.parse().map_err(|_| {
            StoreError::Internal(
                "malformed WhatsApp integration row: invalid organization id".to_owned(),
            )
        })?,
        id: id.parse().map_err(|_| {
            StoreError::Internal(
                "malformed WhatsApp integration row: invalid integration id".to_owned(),
            )
        })?,
        agent_id: agent_id.parse().map_err(|_| {
            StoreError::Internal(
                "malformed WhatsApp integration row: invalid assistant id".to_owned(),
            )
        })?,
        status,
        config_json: serde_json::from_str(&configuration).map_err(|_| {
            StoreError::Internal(
                "malformed WhatsApp integration row: invalid configuration JSON".to_owned(),
            )
        })?,
    })
}

fn row(r: &Row<'_>) -> rusqlite::Result<AdminIntegration> {
    let configuration: String = r.get(7)?;
    let kind: String = r.get(2)?;
    Ok(AdminIntegration {
        id: r.get(0)?,
        agent_id: column_id(r, 1)?,
        kind: canonical_kind(&kind),
        status: r.get(3)?,
        connection_state: r.get(4)?,
        version: r.get::<_, i64>(5)? as u64,
        has_assistant: r.get(8)?,
        has_secret: r.get(6)?,
        configuration: serde_json::from_str(&configuration).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                7,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?,
        encrypted_secrets: r.get(9)?,
    })
}

impl Store {
    pub fn list_integrations(
        &self,
        org: OrgId,
        agent: AgentId,
        page: Page,
    ) -> TransitionOutcome<Vec<AdminIntegration>> {
        self.agents().get(org, agent)?;
        self.list_scoped(org, Some(agent), page)
    }

    pub fn list_org_integrations(
        &self,
        org: OrgId,
        page: Page,
    ) -> TransitionOutcome<Vec<AdminIntegration>> {
        self.list_scoped(org, None, page)
    }

    fn list_scoped(
        &self,
        org: OrgId,
        agent: Option<AgentId>,
        page: Page,
    ) -> TransitionOutcome<Vec<AdminIntegration>> {
        self.read(|conn| {
            let mut q = conn.prepare(&format!(
                "SELECT {COLUMNS} {SOURCE} WHERE {SCOPE} AND (?5 IS NULL OR i.id > ?5) ORDER BY i.id LIMIT ?6"
            ))?;
            let rows = q.query_map(
                params![
                    org.to_string(),
                    agent.map(|x| x.to_string()),
                    RESERVED_AGENT_SLUGS[0],
                    RESERVED_AGENT_SLUGS[1],
                    page.after.map(|x| x.to_string()),
                    page.limit
                ],
                row,
            )?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
    }

    pub fn get_integration(
        &self,
        org: OrgId,
        agent: AgentId,
        id: IntegrationId,
    ) -> TransitionOutcome<AdminIntegration> {
        self.get_scoped(org, Some(agent), id)
    }

    pub fn get_org_integration(
        &self,
        org: OrgId,
        id: IntegrationId,
    ) -> TransitionOutcome<AdminIntegration> {
        self.get_scoped(org, None, id)
    }

    fn get_scoped(
        &self,
        org: OrgId,
        agent: Option<AgentId>,
        id: IntegrationId,
    ) -> TransitionOutcome<AdminIntegration> {
        let item = self.read(|conn| {
            Ok(conn
                .query_row(
                    &format!("SELECT {COLUMNS} {SOURCE} WHERE {SCOPE} AND i.id = ?5"),
                    params![
                        org.to_string(),
                        agent.map(|x| x.to_string()),
                        RESERVED_AGENT_SLUGS[0],
                        RESERVED_AGENT_SLUGS[1],
                        id.to_string()
                    ],
                    row,
                )
                .optional()?)
        })?;
        crate::readers::require(item, "integration", &id.to_string())
    }

    pub fn create_integration(
        &self,
        org: OrgId,
        agent: AgentId,
        kind: String,
        status: String,
    ) -> TransitionOutcome<AdminIntegration> {
        self.create_integration_with_config(
            org,
            agent,
            kind,
            status,
            Value::Object(Default::default()),
            None,
        )
    }

    pub fn create_integration_with_config(
        &self,
        org: OrgId,
        agent: AgentId,
        kind: String,
        status: String,
        configuration: Value,
        secrets: Option<Vec<u8>>,
    ) -> TransitionOutcome<AdminIntegration> {
        self.agents().get(org, agent)?;
        let id = IntegrationId::generate();
        let kind = canonical_kind(&kind);
        let new = NewIntegration {
            id: id.to_string(),
            org: org.to_string(),
            kind,
            status,
            configuration: configuration.to_string(),
            secrets,
            now: self.now(),
        };
        self.write(move |conn| insert_integration(conn, &new, &agent.to_string()))?;
        self.get_integration(org, agent, id)
    }

    pub fn create_org_integration(
        &self,
        org: OrgId,
        agent: Option<AgentId>,
        kind: String,
        status: String,
        configuration: Value,
        secrets: Option<Vec<u8>>,
    ) -> TransitionOutcome<AdminIntegration> {
        let id = IntegrationId::generate();
        let kind = canonical_kind(&kind);
        let new = NewIntegration {
            id: id.to_string(),
            org: org.to_string(),
            kind,
            status,
            configuration: configuration.to_string(),
            secrets,
            now: self.now(),
        };
        let text_org = new.org.clone();
        self.write(move |conn| {
            let agent = match agent {
                Some(agent) => unreserved_agent(conn, &text_org, &agent.to_string())?,
                None => ensure_no_assistant_anchor(conn, &text_org, new.now)?,
            };
            insert_integration(conn, &new, &agent)
        })?;
        self.get_org_integration(org, id)
    }

    pub fn update_integration(
        &self,
        org: OrgId,
        agent: AgentId,
        id: IntegrationId,
        change: IntegrationChange<'_>,
    ) -> TransitionOutcome<AdminIntegration> {
        self.update_scoped(org, Some(agent), id, change, false)?;
        self.get_integration(org, agent, id)
    }

    pub fn update_org_integration(
        &self,
        org: OrgId,
        id: IntegrationId,
        change: IntegrationChange<'_>,
    ) -> TransitionOutcome<AdminIntegration> {
        self.update_scoped(org, None, id, change, false)?;
        self.get_org_integration(org, id)
    }

    pub fn update_integration_requiring_disconnect(
        &self,
        org: OrgId,
        agent: AgentId,
        id: IntegrationId,
        change: IntegrationChange<'_>,
    ) -> TransitionOutcome<AdminIntegration> {
        self.update_scoped(org, Some(agent), id, change, true)?;
        self.get_integration(org, agent, id)
    }

    pub fn update_org_integration_requiring_disconnect(
        &self,
        org: OrgId,
        id: IntegrationId,
        change: IntegrationChange<'_>,
    ) -> TransitionOutcome<AdminIntegration> {
        self.update_scoped(org, None, id, change, true)?;
        self.get_org_integration(org, id)
    }

    fn update_scoped(
        &self,
        org: OrgId,
        agent: Option<AgentId>,
        id: IntegrationId,
        change: IntegrationChange<'_>,
        require_disconnected: bool,
    ) -> TransitionOutcome<()> {
        let now = self.now();
        let IntegrationChange {
            version,
            status,
            state,
            configuration,
            secrets,
        } = change;
        let status = status.map(str::to_owned);
        let state = state.map(str::to_owned);
        let configuration = configuration.map(|value| value.to_string());
        let (clear_secrets, secrets) = match secrets {
            None => (false, None),
            Some(None) => (true, None),
            Some(Some(blob)) => (false, Some(blob.to_vec())),
        };
        self.write(move |conn| {
            let require_disconnected = i64::from(require_disconnected);
            let n = conn.execute(
                "UPDATE integrations SET status=COALESCE(?4,status), connection_state=COALESCE(?5,connection_state), config_json=COALESCE(?6,config_json), secrets_enc=CASE WHEN ?7 THEN NULL ELSE COALESCE(?8,secrets_enc) END, version=version+1, updated_at=?9 WHERE org_id=?1 AND id=?3 AND version=?10 AND (?2 IS NULL OR agent_id=?2) AND (?11=0 OR connection_state='disconnected')",
                params![org.to_string(), agent.map(|x| x.to_string()), id.to_string(), status, state, configuration, clear_secrets, secrets, now, version as i64, require_disconnected],
            )?;
            if n == 0 {
                let current: Option<(i64, String)> = conn
                    .query_row(
                        "SELECT version, connection_state FROM integrations WHERE org_id=?1 AND id=?3 AND (?2 IS NULL OR agent_id=?2)",
                        params![org.to_string(), agent.map(|x| x.to_string()), id.to_string()],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?;
                return Err(StoreError::Domain(match current {
                    Some((current, _)) if current as u64 != version => {
                        DomainError::VersionConflict {
                            entity: "integration",
                            id: id.to_string(),
                            expected: version,
                            current: current as u64,
                        }
                    }
                    Some((_, state)) if require_disconnected != 0 && state != "disconnected" => {
                        DomainError::Conflict {
                            entity: "integration",
                            id: id.to_string(),
                            reason: "the Evolution instance is still connected; disconnect it before changing or removing the explicit instance name".to_owned(),
                        }
                    }
                    Some((current, _)) => DomainError::VersionConflict {
                        entity: "integration",
                        id: id.to_string(),
                        expected: version,
                        current: current as u64,
                    },
                    None => DomainError::NotFound {
                        entity: "integration",
                        id: id.to_string(),
                    },
                }));
            }
            Ok(())
        })
    }

    pub fn delete_integration(
        &self,
        org: OrgId,
        agent: AgentId,
        id: IntegrationId,
    ) -> TransitionOutcome<()> {
        self.delete_scoped(org, Some(agent), id)
    }

    pub fn delete_org_integration(&self, org: OrgId, id: IntegrationId) -> TransitionOutcome<()> {
        self.delete_scoped(org, None, id)
    }

    fn delete_scoped(
        &self,
        org: OrgId,
        agent: Option<AgentId>,
        id: IntegrationId,
    ) -> TransitionOutcome<()> {
        self.write(move |conn| {
            let n = conn.execute(
                "DELETE FROM integrations WHERE org_id=?1 AND id=?3 AND (?2 IS NULL OR agent_id=?2)",
                params![org.to_string(), agent.map(|x| x.to_string()), id.to_string()],
            )?;
            if n == 0 {
                return Err(StoreError::Domain(DomainError::NotFound {
                    entity: "integration",
                    id: id.to_string(),
                }));
            }
            Ok(())
        })
    }
}

impl Store {
    pub fn list_whatsapp_integrations(&self) -> TransitionOutcome<Vec<WhatsAppIntegration>> {
        self.read(|conn| {
            let mut q = conn.prepare(
                "SELECT org_id, id, agent_id, status, config_json, kind FROM integrations ORDER BY org_id, id",
            )?;
            let mut rows = q.query([])?;
            let mut integrations = Vec::new();
            while let Some(row) = rows.next()? {
                let kind: String = row.get(5)?;
                if canonical_kind(&kind) != WHATSAPP_KIND {
                    continue;
                }
                integrations.push(whatsapp_row(row)?);
            }
            Ok(integrations)
        })
    }

    pub fn channel_integration(
        &self,
        org: OrgId,
        integration: IntegrationId,
    ) -> TransitionOutcome<Option<crate::model::ChannelIntegration>> {
        let org_text = org.to_string();
        let integration_text = integration.to_string();
        let found = self.read(move |conn| {
            conn.query_row(
                "SELECT i.agent_id,
                        i.kind, i.status, a.slug NOT IN (?3, ?4),
                        CASE WHEN json_valid(i.config_json)
                                  AND json_type(i.config_json, '$.department_id') = 'text'
                             THEN json_extract(i.config_json, '$.department_id') END
                 FROM integrations i
                 JOIN agents a ON a.org_id = i.org_id AND a.id = i.agent_id
                 WHERE i.org_id = ?1 AND i.id = ?2",
                params![
                    org_text,
                    integration_text,
                    RESERVED_AGENT_SLUGS[0],
                    RESERVED_AGENT_SLUGS[1]
                ],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, bool>(3)?,
                        r.get::<_, Option<String>>(4)?,
                    ))
                },
            )
            .optional()
            .map_err(StoreError::from)
        })?;
        match found {
            None => Ok(None),
            Some((agent, kind, status, has_assistant, department)) => {
                Ok(Some(crate::model::ChannelIntegration {
                    id: integration,
                    agent_id: agent.parse::<AgentId>()?,
                    has_assistant,
                    department_id: department.and_then(|text| text.parse::<DepartmentId>().ok()),
                    kind: canonical_kind(&kind),
                    status,
                }))
            }
        }
    }

    pub fn set_integration_connection_state(
        &self,
        org: OrgId,
        integration: IntegrationId,
        state: &str,
    ) -> TransitionOutcome<bool> {
        let now = self.now();
        let org_text = org.to_string();
        let integration_text = integration.to_string();
        let state = state.to_owned();
        self.write(move |conn| {
            let changed = conn
                .execute(
                    "UPDATE integrations SET connection_state = ?3, updated_at = ?4
                      WHERE org_id = ?1 AND id = ?2",
                    params![org_text, integration_text, state, now],
                )
                .map_err(StoreError::from)?;
            Ok(changed > 0)
        })
    }

    pub fn set_integration_connection_state_for_instance(
        &self,
        org: OrgId,
        integration: IntegrationId,
        declared: Option<&str>,
        expected_instance: &str,
        state: &str,
    ) -> TransitionOutcome<bool> {
        let now = self.now();
        let org_text = org.to_string();
        let integration_text = integration.to_string();
        let declared = declared
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned);
        let expected_instance = expected_instance.to_owned();
        let state = state.to_owned();
        self.write(move |conn| {
            let current: Option<String> = conn
                .query_row(
                    "SELECT config_json FROM integrations WHERE org_id=?1 AND id=?2",
                    params![org_text.as_str(), integration_text.as_str()],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(current) = current else {
                return Ok(false);
            };
            let configuration: Value = serde_json::from_str(&current).map_err(|_| {
                StoreError::Internal(
                    "malformed integration row: invalid configuration JSON".to_owned(),
                )
            })?;
            if effective_instance_for(&configuration, declared.as_deref(), &integration_text)
                != expected_instance
            {
                return Ok(false);
            }
            let changed = conn
                .execute(
                    "UPDATE integrations SET connection_state = ?3, updated_at = ?4
                      WHERE org_id = ?1 AND id = ?2",
                    params![org_text, integration_text, state, now],
                )
                .map_err(StoreError::from)?;
            Ok(changed > 0)
        })
    }

    pub fn set_integration_phone(
        &self,
        org: OrgId,
        integration: IntegrationId,
        phone: &str,
    ) -> TransitionOutcome<bool> {
        let phone = phone.trim();
        if phone.is_empty() {
            return Ok(false);
        }
        let now = self.now();
        let org_text = org.to_string();
        let integration_text = integration.to_string();
        let phone = phone.to_owned();
        self.write(move |conn| {
            let current: Option<String> = conn
                .query_row(
                    "SELECT config_json FROM integrations WHERE org_id = ?1 AND id = ?2",
                    params![org_text, integration_text],
                    |r| r.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            let Some(current) = current else {
                return Ok(false);
            };
            let mut configuration: Value = serde_json::from_str(&current)
                .unwrap_or_else(|_| Value::Object(Default::default()));
            if !configuration.is_object() {
                configuration = Value::Object(Default::default());
            }
            if configuration
                .get(WHATSAPP_PHONE_FIELD)
                .and_then(Value::as_str)
                == Some(phone.as_str())
            {
                return Ok(false);
            }
            if let Some(object) = configuration.as_object_mut() {
                object.insert(WHATSAPP_PHONE_FIELD.to_owned(), Value::String(phone));
            }
            let changed = conn
                .execute(
                    "UPDATE integrations SET config_json = ?3, updated_at = ?4
                      WHERE org_id = ?1 AND id = ?2",
                    params![org_text, integration_text, configuration.to_string(), now],
                )
                .map_err(StoreError::from)?;
            Ok(changed > 0)
        })
    }

    pub fn set_integration_phone_for_instance(
        &self,
        org: OrgId,
        integration: IntegrationId,
        declared: Option<&str>,
        expected_instance: &str,
        phone: &str,
    ) -> TransitionOutcome<bool> {
        let phone = phone.trim();
        if phone.is_empty() {
            return Ok(false);
        }
        let now = self.now();
        let org_text = org.to_string();
        let integration_text = integration.to_string();
        let declared = declared
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned);
        let expected_instance = expected_instance.to_owned();
        let phone = phone.to_owned();
        self.write(move |conn| {
            let current: Option<String> = conn
                .query_row(
                    "SELECT config_json FROM integrations WHERE org_id = ?1 AND id = ?2",
                    params![org_text.as_str(), integration_text.as_str()],
                    |r| r.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            let Some(current) = current else {
                return Ok(false);
            };
            let mut configuration: Value = serde_json::from_str(&current).map_err(|_| {
                StoreError::Internal(
                    "malformed integration row: invalid configuration JSON".to_owned(),
                )
            })?;
            if effective_instance_for(&configuration, declared.as_deref(), &integration_text)
                != expected_instance
            {
                return Ok(false);
            }
            if !configuration.is_object() {
                configuration = Value::Object(Default::default());
            }
            if configuration
                .get(WHATSAPP_PHONE_FIELD)
                .and_then(Value::as_str)
                == Some(phone.as_str())
            {
                return Ok(false);
            }
            if let Some(object) = configuration.as_object_mut() {
                object.insert(WHATSAPP_PHONE_FIELD.to_owned(), Value::String(phone));
            }
            let changed = conn
                .execute(
                    "UPDATE integrations SET config_json = ?3, updated_at = ?4
                      WHERE org_id = ?1 AND id = ?2",
                    params![org_text, integration_text, configuration.to_string(), now],
                )
                .map_err(StoreError::from)?;
            Ok(changed > 0)
        })
    }
}

struct NewIntegration {
    id: String,
    org: String,
    kind: String,
    status: String,
    configuration: String,
    secrets: Option<Vec<u8>>,
    now: i64,
}

fn insert_integration(
    conn: &Connection,
    new: &NewIntegration,
    agent: &str,
) -> TransitionOutcome<()> {
    conn.execute(
        "INSERT INTO integrations (id, org_id, agent_id, kind, status, config_json, secrets_enc, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
        params![
            new.id,
            new.org,
            agent,
            new.kind,
            new.status,
            new.configuration,
            new.secrets,
            new.now
        ],
    )?;
    Ok(())
}

fn unreserved_agent(conn: &Connection, org: &str, id: &str) -> TransitionOutcome<String> {
    let slug: Option<String> = conn
        .query_row(
            "SELECT slug FROM agents WHERE org_id = ?1 AND id = ?2",
            params![org, id],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    match slug {
        Some(slug) if !RESERVED_AGENT_SLUGS.contains(&slug.as_str()) => Ok(id.to_owned()),
        _ => Err(StoreError::Domain(DomainError::NotFound {
            entity: "agent",
            id: id.to_owned(),
        })),
    }
}
