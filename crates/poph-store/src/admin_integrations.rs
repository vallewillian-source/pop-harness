use crate::{
    Store,
    error::{StoreError, TransitionOutcome},
    model::{ChannelIntegration, IntegrationOwner, LIMIT_ACTOR_ID, Page, Status, owner_kind_of},
    repos::{
        RESERVED_AGENT_SLUGS, SLUG_NO_ASSISTANT, clear_contact_list_for_owner_change, column_id,
        ensure_no_assistant_anchor, repoint_conversations_for_integration_agent, require_active,
        require_no_assistant_anchor_available, write_org_event,
    },
};
use poph_types::{AgentId, AuditId, DepartmentId, DomainError, IntegrationId, OrgId};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;

pub const WHATSAPP_PHONE_FIELD: &str = "phone";
const WHATSAPP_KIND: &str = "whatsapp";
const WHATSAPP_INSTANCE_FIELD: &str = "evolution_instance_name";
const WHATSAPP_DEPARTMENT_FIELD: &str = "department_id";
const ACTION_AGENT_CHANGED: &str = "integration_agent_changed";
const ACTION_OWNER_CHANGED: &str = "integration.owner_changed";
const EVENT_INTEGRATION_UPDATED: &str = "integration.updated";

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

const COLUMNS: &str = "i.id, i.agent_id, i.kind, i.status, i.connection_state, i.version, i.secrets_enc IS NOT NULL, i.config_json, a.slug NOT IN (?3, ?4), i.secrets_enc, i.owner_actor_id";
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

#[derive(Debug)]
pub struct IntegrationAgentChange<'a> {
    pub target: Option<AgentId>,
    pub owner_target: Option<IntegrationOwner>,
    pub department: Option<DepartmentId>,
    pub expected_version: u64,
    pub require_disconnected: bool,
    pub status: Option<&'a str>,
    pub configuration: Option<&'a Value>,
    pub secrets: Option<Option<&'a [u8]>>,
    pub actor_kind: &'a str,
    pub actor_id: &'a str,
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
    pub owner_actor_id: Option<String>,
    pub configuration: Value,
    pub encrypted_secrets: Option<Vec<u8>>,
}

impl AdminIntegration {
    pub fn owner_kind(&self) -> &'static str {
        owner_kind_of(self.has_assistant, self.owner_actor_id.as_deref())
    }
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
            .field("owner_actor_id", &self.owner_actor_id)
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
        owner_actor_id: r.get(10)?,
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
        self.list_scoped(org, Some(agent), page, None)
    }

    pub fn list_org_integrations(
        &self,
        org: OrgId,
        page: Page,
        owner: Option<&str>,
    ) -> TransitionOutcome<Vec<AdminIntegration>> {
        self.list_scoped(org, None, page, owner)
    }

    fn list_scoped(
        &self,
        org: OrgId,
        agent: Option<AgentId>,
        page: Page,
        owner: Option<&str>,
    ) -> TransitionOutcome<Vec<AdminIntegration>> {
        let owner = owner.map(str::to_owned);
        self.read(|conn| {
            let mut q = conn.prepare(&format!(
                "SELECT {COLUMNS} {SOURCE} WHERE {SCOPE} AND (?5 IS NULL OR i.id > ?5) AND (?7 IS NULL OR i.owner_actor_id = ?7) ORDER BY i.id LIMIT ?6"
            ))?;
            let rows = q.query_map(
                params![
                    org.to_string(),
                    agent.map(|x| x.to_string()),
                    RESERVED_AGENT_SLUGS[0],
                    RESERVED_AGENT_SLUGS[1],
                    page.after.map(|x| x.to_string()),
                    page.limit,
                    owner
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
        self.write(move |conn| insert_integration(conn, &new, &agent.to_string(), None))?;
        self.get_integration(org, agent, id)
    }

    pub fn create_org_integration(
        &self,
        org: OrgId,
        owner: IntegrationOwner,
        kind: String,
        status: String,
        configuration: Value,
        secrets: Option<Vec<u8>>,
    ) -> TransitionOutcome<AdminIntegration> {
        let owner = match owner {
            IntegrationOwner::Member(actor) => {
                let actor = validate_member_actor(&actor)?;
                reject_member_department(&configuration)?;
                IntegrationOwner::Member(actor)
            }
            other => other,
        };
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
            let (agent, owner_actor_id) = match owner {
                IntegrationOwner::Agent(agent) => {
                    (unreserved_agent(conn, &text_org, &agent.to_string())?, None)
                }
                IntegrationOwner::Member(actor) => {
                    require_active(conn, &text_org, &actor)?;
                    (
                        ensure_no_assistant_anchor(conn, &text_org, new.now)?,
                        Some(actor),
                    )
                }
                IntegrationOwner::None => {
                    (ensure_no_assistant_anchor(conn, &text_org, new.now)?, None)
                }
            };
            insert_integration(conn, &new, &agent, owner_actor_id.as_deref())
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
            let configuration = if let Some(next) = configuration {
                let current: Option<(String, Option<String>)> = conn
                    .query_row(
                        "SELECT config_json, owner_actor_id FROM integrations WHERE org_id=?1 AND id=?2 AND (?3 IS NULL OR agent_id=?3)",
                        params![
                            org.to_string(),
                            id.to_string(),
                            agent.map(|item| item.to_string())
                        ],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()
                    .map_err(StoreError::from)?;
                let owner_present = current
                    .as_ref()
                    .is_some_and(|(_, owner_actor_id)| owner_actor_id.is_some());
                let next =
                    preserve_server_configuration(current.map(|(current, _)| current), next);
                if owner_present {
                    let value: Value = serde_json::from_str(&next).map_err(|_| {
                        StoreError::Internal(
                            "malformed integration row: invalid configuration JSON".to_owned(),
                        )
                    })?;
                    reject_member_department(&value)?;
                }
                Some(next)
            } else {
                None
            };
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

    pub fn validate_integration_agent_change(
        &self,
        org: OrgId,
        integration: IntegrationId,
        target: Option<AgentId>,
        department: Option<DepartmentId>,
        expected_version: u64,
    ) -> TransitionOutcome<()> {
        let owner = match target {
            Some(agent) => IntegrationOwner::Agent(agent),
            None => IntegrationOwner::None,
        };
        self.validate_integration_change_target(
            org,
            integration,
            &owner,
            department,
            expected_version,
        )
    }

    pub fn validate_integration_change_target(
        &self,
        org: OrgId,
        integration: IntegrationId,
        owner: &IntegrationOwner,
        department: Option<DepartmentId>,
        expected_version: u64,
    ) -> TransitionOutcome<()> {
        let now = self.now();
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        let owner = owner.clone();
        self.write(move |conn| {
            let row = load_integration_in(conn, &text_org, &text_integration, expected_version)?;
            validate_owner_change_in(conn, &text_org, &row, &owner, department, now, false)?;
            Ok(())
        })
    }

    pub fn change_integration_agent(
        &self,
        org: OrgId,
        integration: IntegrationId,
        change: IntegrationAgentChange<'_>,
    ) -> TransitionOutcome<AdminIntegration> {
        let now = self.now();
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        let IntegrationAgentChange {
            target,
            owner_target,
            department,
            expected_version,
            require_disconnected,
            status,
            configuration,
            secrets,
            actor_kind,
            actor_id,
        } = change;
        let status = status.map(str::to_owned);
        let configuration = configuration.cloned();
        let (clear_secrets, secrets) = match secrets {
            None => (false, None),
            Some(None) => (true, None),
            Some(Some(blob)) => (false, Some(blob.to_vec())),
        };
        let actor_kind = actor_kind.to_owned();
        let actor_id = actor_id.to_owned();
        let owner = owner_target.unwrap_or(match target {
            Some(agent) => IntegrationOwner::Agent(agent),
            None => IntegrationOwner::None,
        });
        let assistant_target = match &owner {
            IntegrationOwner::Agent(agent) => Some(*agent),
            IntegrationOwner::Member(_) | IntegrationOwner::None => None,
        };
        let has_assistant_target = assistant_target.is_some();
        self.write(move |conn| {
            let existing =
                load_integration_in(conn, &text_org, &text_integration, expected_version)?;
            if require_disconnected && existing.connection_state != "disconnected" {
                return Err(StoreError::Domain(DomainError::Conflict {
                    entity: "integration",
                    id: text_integration.clone(),
                    reason: "the Evolution instance is still connected; disconnect it before changing or removing the explicit instance name".to_owned(),
                }));
            }
            let member_target = match &owner {
                IntegrationOwner::Member(actor) => Some(validate_member_actor(actor)?),
                IntegrationOwner::Agent(_) | IntegrationOwner::None => None,
            };
            if member_target.is_some()
                && let Some(overlay) = configuration.as_ref()
            {
                reject_member_department(overlay)?;
            }
            let is_whatsapp = canonical_kind(&existing.kind) == WHATSAPP_KIND;
            let target_agent = validate_owner_change_in(
                conn,
                &text_org,
                &existing,
                &owner,
                department,
                now,
                true,
            )?
            .ok_or_else(|| {
                StoreError::Internal("the no-assistant anchor was not resolved".to_owned())
            })?;
            let previous_slug: Option<String> = conn
                .query_row(
                    "SELECT slug FROM agents WHERE org_id = ?1 AND id = ?2",
                    params![text_org, existing.current_agent],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            let previous_agent_id = match previous_slug.as_deref() {
                Some(slug) if !RESERVED_AGENT_SLUGS.contains(&slug) => {
                    Some(existing.current_agent.clone())
                }
                _ => None,
            };
            let mut value = parse_configuration_object(&existing.config_json)?;
            let mut final_configuration: Option<String> = None;
            if let Some(overlay) = configuration.as_ref() {
                apply_configuration_overlay(&mut value, overlay, is_whatsapp)?;
                if is_whatsapp {
                    adjust_department(&mut value, department, has_assistant_target);
                }
                final_configuration = Some(value.to_string());
            } else if is_whatsapp {
                let had_department = value
                    .as_object()
                    .is_some_and(|map| map.contains_key(WHATSAPP_DEPARTMENT_FIELD));
                adjust_department(&mut value, department, has_assistant_target);
                if !has_assistant_target || had_department {
                    final_configuration = Some(value.to_string());
                }
            }
            if member_target.is_some() {
                reject_member_department(&value)?;
            }
            let require_disconnected_flag = i64::from(require_disconnected);
            let updated = conn
                .execute(
                    "UPDATE integrations
                        SET agent_id = ?3,
                            owner_actor_id = ?11,
                            status = COALESCE(?4, status),
                            config_json = COALESCE(?5, config_json),
                            secrets_enc = CASE WHEN ?6 THEN NULL ELSE COALESCE(?7, secrets_enc) END,
                            version = version + 1,
                            updated_at = ?8
                      WHERE org_id = ?1 AND id = ?2 AND version = ?9
                        AND (?10 = 0 OR connection_state = 'disconnected')",
                    params![
                        text_org,
                        text_integration,
                        target_agent,
                        status,
                        final_configuration,
                        clear_secrets,
                        secrets,
                        now,
                        expected_version as i64,
                        require_disconnected_flag,
                        member_target
                    ],
                )
                .map_err(StoreError::from)?;
            if updated == 0 {
                let current: Option<(i64, String)> = conn
                    .query_row(
                        "SELECT version, connection_state FROM integrations WHERE org_id = ?1 AND id = ?2",
                        params![text_org, text_integration],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()
                    .map_err(StoreError::from)?;
                return Err(StoreError::Domain(match current {
                    Some((_, state))
                        if require_disconnected_flag != 0 && state != "disconnected" =>
                    {
                        DomainError::Conflict {
                            entity: "integration",
                            id: text_integration.clone(),
                            reason: "the Evolution instance is still connected; disconnect it before changing or removing the explicit instance name".to_owned(),
                        }
                    }
                    Some((current, _)) => DomainError::VersionConflict {
                        entity: "integration",
                        id: text_integration.clone(),
                        expected: expected_version,
                        current: current.max(0) as u64,
                    },
                    None => DomainError::NotFound {
                        entity: "integration",
                        id: text_integration.clone(),
                    },
                }));
            }
            let same_target =
                existing.current_agent == target_agent && existing.owner_actor_id == member_target;
            let previous_owner_id = existing.owner_actor_id.clone();
            let changed = if same_target {
                Vec::new()
            } else {
                repoint_conversations_for_integration_agent(
                    conn,
                    &text_org,
                    &text_integration,
                    &target_agent,
                    !has_assistant_target,
                    member_target.as_deref(),
                    previous_owner_id.as_deref(),
                    department,
                    now,
                    &actor_id,
                )?
            };
            let owner_actor_id = member_target.clone();
            if previous_owner_id != owner_actor_id {
                clear_contact_list_for_owner_change(
                    conn,
                    &text_org,
                    &text_integration,
                    now,
                )?;
            }
            let agent_id_text = assistant_target.map(|agent| agent.to_string());
            let department_text = department.map(|id| id.to_string());
            let changed_count = changed.len();
            let detail = serde_json::json!({
                "previous_agent_id": &previous_agent_id,
                "agent_id": &agent_id_text,
                "department_id": &department_text,
                "conversations_changed": changed_count,
            });
            insert_integration_audit(
                conn,
                &text_org,
                &actor_kind,
                &actor_id,
                ACTION_AGENT_CHANGED,
                &text_integration,
                &detail.to_string(),
                now,
            )?;
            if previous_owner_id != owner_actor_id {
                let owner_detail = serde_json::json!({
                    "previous_owner_actor_id": &previous_owner_id,
                    "owner_actor_id": &owner_actor_id,
                    "owner_kind": owner_kind_of(has_assistant_target, owner_actor_id.as_deref()),
                    "previous_agent_id": &previous_agent_id,
                    "agent_id": &agent_id_text,
                    "department_id": &department_text,
                    "conversations_changed": changed_count,
                });
                insert_integration_audit(
                    conn,
                    &text_org,
                    &actor_kind,
                    &actor_id,
                    ACTION_OWNER_CHANGED,
                    &text_integration,
                    &owner_detail.to_string(),
                    now,
                )?;
            }
            let event_detail = serde_json::json!({
                "integration_id": &text_integration,
                "owner_kind": owner_kind_of(has_assistant_target, owner_actor_id.as_deref()),
                "owner_actor_id": &owner_actor_id,
                "previous_owner_actor_id": &previous_owner_id,
                "agent_id": &agent_id_text,
                "previous_agent_id": &previous_agent_id,
                "department_id": &department_text,
                "conversations_changed": changed_count,
            });
            write_org_event(
                conn,
                &text_org,
                None,
                EVENT_INTEGRATION_UPDATED,
                &event_detail.to_string(),
                now,
            )?;
            Ok(())
        })?;
        self.get_org_integration(org, integration)
    }
}

struct IntegrationRow {
    current_agent: String,
    kind: String,
    connection_state: String,
    config_json: String,
    owner_actor_id: Option<String>,
}

fn load_integration_in(
    conn: &Connection,
    org: &str,
    integration: &str,
    expected_version: u64,
) -> TransitionOutcome<IntegrationRow> {
    let existing: Option<(String, String, String, i64, String, Option<String>)> = conn
        .query_row(
            "SELECT agent_id, kind, connection_state, version, config_json, owner_actor_id
               FROM integrations WHERE org_id = ?1 AND id = ?2",
            params![org, integration],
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
    let Some((current_agent, kind, connection_state, version, config_json, owner_actor_id)) =
        existing
    else {
        return Err(StoreError::Domain(DomainError::NotFound {
            entity: "integration",
            id: integration.to_owned(),
        }));
    };
    if version.max(0) as u64 != expected_version {
        return Err(StoreError::Domain(DomainError::VersionConflict {
            entity: "integration",
            id: integration.to_owned(),
            expected: expected_version,
            current: version.max(0) as u64,
        }));
    }
    Ok(IntegrationRow {
        current_agent,
        kind,
        connection_state,
        config_json,
        owner_actor_id,
    })
}

#[allow(clippy::too_many_arguments)]
fn validate_owner_change_in(
    conn: &Connection,
    org: &str,
    row: &IntegrationRow,
    owner: &IntegrationOwner,
    department: Option<DepartmentId>,
    now: i64,
    create_anchor: bool,
) -> TransitionOutcome<Option<String>> {
    let is_whatsapp = canonical_kind(&row.kind) == WHATSAPP_KIND;
    match owner {
        IntegrationOwner::Agent(agent) => {
            let target = resolve_agent_target(conn, org, Some(*agent), now, create_anchor)?;
            validate_department_in(conn, org, is_whatsapp, Some(*agent), department)?;
            Ok(target)
        }
        IntegrationOwner::Member(actor) => {
            let actor = validate_member_actor(actor)?;
            if department.is_some() {
                return Err(validation(
                    "department_id",
                    "a channel owned by a member does not accept a department",
                ));
            }
            require_active(conn, org, &actor)?;
            resolve_agent_target(conn, org, None, now, create_anchor)
        }
        IntegrationOwner::None => {
            let target = resolve_agent_target(conn, org, None, now, create_anchor)?;
            validate_department_in(conn, org, is_whatsapp, None, department)?;
            Ok(target)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn insert_integration_audit(
    conn: &Connection,
    org: &str,
    actor_kind: &str,
    actor_id: &str,
    action: &str,
    integration: &str,
    detail: &str,
    now: i64,
) -> TransitionOutcome<()> {
    conn.execute(
        "INSERT INTO audit_log
            (id, org_id, actor_kind, actor_id, action, entity, entity_id, detail_json,
             created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'integration', ?6, ?7, ?8)",
        params![
            AuditId::generate().to_string(),
            org,
            actor_kind,
            actor_id,
            action,
            integration,
            detail,
            now
        ],
    )
    .map_err(|error| {
        StoreError::from_write_with("actor_kind", &[("actor_kind", "actor_kind")], error)
    })?;
    Ok(())
}

fn resolve_agent_target(
    conn: &Connection,
    org: &str,
    target: Option<AgentId>,
    now: i64,
    create_anchor: bool,
) -> TransitionOutcome<Option<String>> {
    match target {
        Some(agent) => {
            let found: Option<(String, String)> = conn
                .query_row(
                    "SELECT status, slug FROM agents WHERE org_id = ?1 AND id = ?2",
                    params![org, agent.to_string()],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(StoreError::from)?;
            match found {
                Some((_, slug)) if RESERVED_AGENT_SLUGS.contains(&slug.as_str()) => {
                    Err(validation(
                        "agent_id",
                        "provide an active, non-reserved assistant of the organization",
                    ))
                }
                Some((status, _)) if status != Status::Active.as_text() => {
                    Err(validation("agent_id", "the assistant is not active"))
                }
                Some(_) => Ok(Some(agent.to_string())),
                None => Err(validation(
                    "agent_id",
                    "provide an active, non-reserved assistant of the organization",
                )),
            }
        }
        None if create_anchor => ensure_no_assistant_anchor(conn, org, now).map(Some),
        None => {
            require_no_assistant_anchor_available(conn, org)?;
            Ok(None)
        }
    }
}

fn validate_department_in(
    conn: &Connection,
    org: &str,
    is_whatsapp: bool,
    target: Option<AgentId>,
    department: Option<DepartmentId>,
) -> TransitionOutcome<()> {
    if !is_whatsapp {
        return Ok(());
    }
    match target {
        Some(_) => {
            if department.is_some() {
                return Err(validation(
                    "department_id",
                    "only a channel without an assistant accepts a department",
                ));
            }
            Ok(())
        }
        None => match department {
            Some(department) => {
                let found: Option<String> = conn
                    .query_row(
                        "SELECT status FROM departments WHERE org_id = ?1 AND id = ?2",
                        params![org, department.to_string()],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(StoreError::from)?;
                if found.as_deref() != Some(Status::Active.as_text()) {
                    return Err(validation(
                        "department_id",
                        "provide an active department of the organization",
                    ));
                }
                Ok(())
            }
            None => {
                let active: bool = conn
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM departments WHERE org_id = ?1 AND status = ?2)",
                        params![org, Status::Active.as_text()],
                        |row| row.get(0),
                    )
                    .map_err(StoreError::from)?;
                if active {
                    return Err(StoreError::Domain(DomainError::DepartmentRequired));
                }
                Ok(())
            }
        },
    }
}

fn preserve_server_configuration(current: Option<String>, next: String) -> String {
    let Some(current) = current else {
        return next;
    };
    let Ok(mut next_value) = serde_json::from_str::<Value>(&next) else {
        return next;
    };
    let Ok(current_value) = serde_json::from_str::<Value>(&current) else {
        return next;
    };
    let Some(phone) = current_value
        .get(WHATSAPP_PHONE_FIELD)
        .filter(|value| !value.is_null())
    else {
        return next;
    };
    let Some(map) = next_value.as_object_mut() else {
        return next;
    };
    if map.contains_key(WHATSAPP_PHONE_FIELD) {
        return next;
    }
    map.insert(WHATSAPP_PHONE_FIELD.to_owned(), phone.clone());
    next_value.to_string()
}

fn parse_configuration_object(current: &str) -> TransitionOutcome<Value> {
    let value: Value = serde_json::from_str(current).map_err(|_| {
        StoreError::Internal("malformed integration row: invalid configuration JSON".to_owned())
    })?;
    if !value.is_object() {
        return Err(StoreError::Internal(
            "malformed integration row: configuration is not an object".to_owned(),
        ));
    }
    Ok(value)
}

fn apply_configuration_overlay(
    configuration: &mut Value,
    overlay: &Value,
    is_whatsapp: bool,
) -> TransitionOutcome<()> {
    let Some(entries) = overlay.as_object() else {
        return Err(validation("config_json", "must be an object"));
    };
    let Some(map) = configuration.as_object_mut() else {
        return Err(StoreError::Internal(
            "malformed integration row: configuration is not an object".to_owned(),
        ));
    };
    for (key, value) in entries {
        if key == WHATSAPP_PHONE_FIELD {
            return Err(validation(
                "config_json",
                "the phone is managed by the server and cannot be changed through this route",
            ));
        }
        if is_whatsapp && key != WHATSAPP_INSTANCE_FIELD && key != WHATSAPP_DEPARTMENT_FIELD {
            return Err(validation(
                "config_json",
                "only `evolution_instance_name` and `department_id` can be changed through this route",
            ));
        }
        match key.as_str() {
            WHATSAPP_INSTANCE_FIELD if is_whatsapp => {
                if value.is_null() {
                    map.remove(key);
                } else {
                    map.insert(key.clone(), value.clone());
                }
            }
            WHATSAPP_DEPARTMENT_FIELD if is_whatsapp => {}
            _ => {
                map.insert(key.clone(), value.clone());
            }
        }
    }
    Ok(())
}

fn validation(field: &'static str, reason: &str) -> StoreError {
    StoreError::Domain(DomainError::Validation {
        field,
        reason: reason.to_owned(),
    })
}

pub(crate) fn validate_member_actor(actor: &str) -> TransitionOutcome<String> {
    let clean = actor.trim();
    if clean.is_empty() || clean.chars().count() > LIMIT_ACTOR_ID {
        return Err(validation(
            "owner_actor_id",
            &format!("provide 1 to {LIMIT_ACTOR_ID} characters"),
        ));
    }
    Ok(clean.to_owned())
}

pub(crate) fn reject_member_department(configuration: &Value) -> TransitionOutcome<()> {
    if configuration
        .as_object()
        .is_some_and(|map| map.contains_key(WHATSAPP_DEPARTMENT_FIELD))
    {
        return Err(validation(
            "department_id",
            "a channel owned by a member does not accept a department",
        ));
    }
    Ok(())
}

pub(crate) fn validate_stored_member_owner(
    conn: &Connection,
    org: &str,
    agent_id: &str,
    owner_actor_id: &str,
    config_json: &str,
) -> TransitionOutcome<()> {
    let clean = validate_member_actor(owner_actor_id)?;
    if clean != owner_actor_id {
        return Err(validation(
            "owner_actor_id",
            "provide the actor id without surrounding spaces",
        ));
    }
    require_active(conn, org, &clean)?;
    let anchor: bool = conn
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM agents
                 WHERE org_id = ?1 AND id = ?2 AND slug = ?3
                   AND provider = 'internal' AND model = 'internal' AND status = ?4
            )",
            params![org, agent_id, SLUG_NO_ASSISTANT, Status::Archived.as_text()],
            |row| row.get(0),
        )
        .map_err(StoreError::from)?;
    if !anchor {
        return Err(validation(
            "agent_id",
            "a channel owned by a member must use the no-assistant anchor",
        ));
    }
    let configuration: Value = serde_json::from_str(config_json).map_err(|_| {
        validation(
            "config_json",
            "a member-owned channel must carry a JSON object configuration",
        )
    })?;
    reject_member_department(&configuration)
}

pub(crate) fn channel_integration_in(
    conn: &Connection,
    org: &str,
    integration: &str,
    integration_id: IntegrationId,
) -> TransitionOutcome<Option<ChannelIntegration>> {
    let found = conn
        .query_row(
            "SELECT i.agent_id,
                    i.kind, i.status, a.slug NOT IN (?3, ?4),
                    i.owner_actor_id,
                    CASE WHEN json_valid(i.config_json)
                              AND json_type(i.config_json, '$.department_id') = 'text'
                         THEN json_extract(i.config_json, '$.department_id') END
             FROM integrations i
             JOIN agents a ON a.org_id = i.org_id AND a.id = i.agent_id
             WHERE i.org_id = ?1 AND i.id = ?2",
            params![
                org,
                integration,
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
                    r.get::<_, Option<String>>(5)?,
                ))
            },
        )
        .optional()
        .map_err(StoreError::from)?;
    match found {
        None => Ok(None),
        Some((agent, kind, status, has_assistant, owner_actor_id, department)) => {
            Ok(Some(ChannelIntegration {
                id: integration_id,
                agent_id: agent.parse::<AgentId>()?,
                has_assistant,
                owner_actor_id,
                department_id: department.and_then(|text| text.parse::<DepartmentId>().ok()),
                kind: canonical_kind(&kind),
                status,
            }))
        }
    }
}

fn adjust_department(
    configuration: &mut Value,
    department: Option<DepartmentId>,
    has_assistant: bool,
) {
    if !configuration.is_object() {
        *configuration = Value::Object(Default::default());
    }
    if let Some(map) = configuration.as_object_mut() {
        match (has_assistant, department) {
            (false, Some(department)) => {
                map.insert(
                    WHATSAPP_DEPARTMENT_FIELD.to_owned(),
                    Value::String(department.to_string()),
                );
            }
            _ => {
                map.remove(WHATSAPP_DEPARTMENT_FIELD);
            }
        }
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
    ) -> TransitionOutcome<Option<ChannelIntegration>> {
        let org_text = org.to_string();
        let integration_text = integration.to_string();
        self.read(move |conn| {
            channel_integration_in(conn, &org_text, &integration_text, integration)
        })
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
            let mut configuration = parse_configuration_object(&current)?;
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
            let mut configuration = parse_configuration_object(&current)?;
            if effective_instance_for(&configuration, declared.as_deref(), &integration_text)
                != expected_instance
            {
                return Ok(false);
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
    owner_actor_id: Option<&str>,
) -> TransitionOutcome<()> {
    conn.execute(
        "INSERT INTO integrations (id, org_id, agent_id, owner_actor_id, kind, status, config_json, secrets_enc, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)",
        params![
            new.id,
            new.org,
            agent,
            owner_actor_id,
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
