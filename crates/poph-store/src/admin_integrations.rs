use crate::{
    Store,
    error::{StoreError, TransitionOutcome},
    model::{
        ClaimOutcome, ConnectOutcome, ConnectionToken, Holder, PAIRING_REJECTION_FIELD, Page,
        PairingRejection, pairing_rejection_from_config,
    },
    repos::{RESERVED_AGENT_SLUGS, column_id, ensure_no_assistant_anchor},
};
use poph_types::{AgentId, DepartmentId, DomainError, IntegrationId, OrgId};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;

pub const WHATSAPP_PHONE_FIELD: &str = "phone";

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
    pub pairing_rejection: Option<PairingRejection>,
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
            .field("pairing_rejection", &self.pairing_rejection)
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
    pub pairing_rejection: Option<PairingRejection>,
}

fn whatsapp_row(r: &Row<'_>) -> rusqlite::Result<WhatsAppIntegration> {
    let org_id: String = r.get(0)?;
    let id: String = r.get(1)?;
    let agent_id: String = r.get(2)?;
    let status: String = r.get(3)?;
    let configuration: String = r.get(4)?;
    let config_json: Value =
        serde_json::from_str(&configuration).unwrap_or_else(|_| Value::Object(Default::default()));
    Ok(WhatsAppIntegration {
        org_id: org_id.parse().map_err(|error: DomainError| {
            rusqlite::Error::FromSqlConversionFailure(
                0,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?,
        id: id.parse().map_err(|error: DomainError| {
            rusqlite::Error::FromSqlConversionFailure(
                1,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?,
        agent_id: agent_id.parse().map_err(|error: DomainError| {
            rusqlite::Error::FromSqlConversionFailure(
                2,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?,
        status,
        pairing_rejection: pairing_rejection_from_config(&config_json),
        config_json,
    })
}

fn row(r: &Row<'_>) -> rusqlite::Result<AdminIntegration> {
    let configuration: String = r.get(7)?;
    let configuration: Value =
        serde_json::from_str(&configuration).unwrap_or_else(|_| Value::Object(Default::default()));
    Ok(AdminIntegration {
        id: r.get(0)?,
        agent_id: column_id(r, 1)?,
        kind: r.get(2)?,
        status: r.get(3)?,
        connection_state: r.get(4)?,
        version: r.get::<_, i64>(5)? as u64,
        has_assistant: r.get(8)?,
        has_secret: r.get(6)?,
        pairing_rejection: pairing_rejection_from_config(&configuration),
        configuration,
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
        self.update_scoped(org, Some(agent), id, change)?;
        self.get_integration(org, agent, id)
    }

    pub fn update_org_integration(
        &self,
        org: OrgId,
        id: IntegrationId,
        change: IntegrationChange<'_>,
    ) -> TransitionOutcome<AdminIntegration> {
        self.update_scoped(org, None, id, change)?;
        self.get_org_integration(org, id)
    }

    fn update_scoped(
        &self,
        org: OrgId,
        agent: Option<AgentId>,
        id: IntegrationId,
        change: IntegrationChange<'_>,
    ) -> TransitionOutcome<()> {
        let now = self.now();
        let IntegrationChange {
            version,
            status,
            state,
            configuration,
            secrets,
        } = change;
        if let Some(value) = state {
            reject_connected_state(value)?;
        }
        let status = status.map(str::to_owned);
        let state = state.map(str::to_owned);
        let configuration = configuration.map(|value| value.to_string());
        let (clear_secrets, secrets) = match secrets {
            None => (false, None),
            Some(None) => (true, None),
            Some(Some(blob)) => (false, Some(blob.to_vec())),
        };
        self.write(move |conn| {
            let n = conn.execute(
                "UPDATE integrations SET status=COALESCE(?4,status), connection_state=COALESCE(?5,connection_state), config_json=COALESCE(?6,config_json), secrets_enc=CASE WHEN ?7 THEN NULL ELSE COALESCE(?8,secrets_enc) END, version=version+1, updated_at=?9 WHERE org_id=?1 AND id=?3 AND version=?10 AND (?2 IS NULL OR agent_id=?2)",
                params![org.to_string(), agent.map(|x| x.to_string()), id.to_string(), status, state, configuration, clear_secrets, secrets, now, version as i64],
            )?;
            if n == 0 {
                let current: Option<i64> = conn
                    .query_row(
                        "SELECT version FROM integrations WHERE org_id=?1 AND id=?3 AND (?2 IS NULL OR agent_id=?2)",
                        params![org.to_string(), agent.map(|x| x.to_string()), id.to_string()],
                        |r| r.get(0),
                    )
                    .optional()?;
                return Err(StoreError::Domain(match current {
                    Some(current) => DomainError::VersionConflict {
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
                "SELECT org_id, id, agent_id, status, config_json FROM integrations WHERE kind = 'whatsapp' ORDER BY org_id, id",
            )?;
            let rows = q.query_map([], whatsapp_row)?;
            let mut integrations = Vec::new();
            for row in rows {
                match row {
                    Ok(integration) => integrations.push(integration),
                    Err(_) => tracing::warn!(
                        target: "poph_store",
                        "skipped a malformed WhatsApp integration row"
                    ),
                }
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
                "SELECT i.agent_id, i.kind, i.status, a.slug NOT IN (?3, ?4),
                        CASE WHEN json_valid(i.config_json)
                                  AND json_type(i.config_json, '$.department_id') = 'text'
                             THEN json_extract(i.config_json, '$.department_id') END,
                        i.config_json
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
                        r.get::<_, String>(5)?,
                    ))
                },
            )
            .optional()
            .map_err(StoreError::from)
        })?;
        match found {
            None => Ok(None),
            Some((agent, kind, status, has_assistant, department, configuration)) => {
                let configuration: Value = serde_json::from_str(&configuration)
                    .unwrap_or_else(|_| Value::Object(Default::default()));
                Ok(Some(crate::model::ChannelIntegration {
                    id: integration,
                    agent_id: agent.parse::<AgentId>()?,
                    has_assistant,
                    department_id: department.and_then(|text| text.parse::<DepartmentId>().ok()),
                    kind,
                    status,
                    pairing_rejection: pairing_rejection_from_config(&configuration),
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
        reject_connected_state(state)?;
        let now = self.now();
        let org_text = org.to_string();
        let integration_text = integration.to_string();
        let state = state.to_owned();
        self.write(move |conn| {
            let changed = conn
                .execute(
                    "UPDATE integrations SET connection_state = ?3,
                            updated_at = CASE WHEN updated_at >= ?4 THEN updated_at + 1 ELSE ?4 END
                      WHERE org_id = ?1 AND id = ?2",
                    params![org_text, integration_text, state, now],
                )
                .map_err(StoreError::from)?;
            Ok(changed > 0)
        })
    }

    pub fn claim_integration_phone(
        &self,
        org: OrgId,
        integration: IntegrationId,
        digits: &str,
    ) -> TransitionOutcome<ClaimOutcome> {
        let digits = normalized_digits(digits)?;
        let now = self.now();
        let integration_text = integration.to_string();
        self.write(move |conn| {
            match transition_phone(
                conn,
                org,
                &integration_text,
                Some(&digits),
                now,
                ClaimMode::ClaimOnly,
                None,
            )? {
                ConnectOutcome::Connected(Some(outcome)) => Ok(outcome),
                other => Err(StoreError::Internal(format!(
                    "unexpected claim transition outcome: {other:?}"
                ))),
            }
        })
    }

    pub fn connect_integration_with_phone(
        &self,
        org: OrgId,
        integration: IntegrationId,
        digits: &str,
    ) -> TransitionOutcome<ClaimOutcome> {
        let digits = normalized_digits(digits)?;
        let now = self.now();
        let integration_text = integration.to_string();
        self.write(move |conn| {
            match transition_phone(
                conn,
                org,
                &integration_text,
                Some(&digits),
                now,
                ClaimMode::Connect,
                None,
            )? {
                ConnectOutcome::Connected(Some(outcome)) => Ok(outcome),
                other => Err(StoreError::Internal(format!(
                    "unexpected connect transition outcome: {other:?}"
                ))),
            }
        })
    }

    pub fn connection_token(
        &self,
        org: OrgId,
        integration: IntegrationId,
    ) -> TransitionOutcome<Option<ConnectionToken>> {
        let org_text = org.to_string();
        let integration_text = integration.to_string();
        self.read(move |conn| {
            conn.query_row(
                "SELECT updated_at, version FROM integrations WHERE org_id = ?1 AND id = ?2",
                params![org_text, integration_text],
                |row| {
                    Ok(ConnectionToken {
                        updated_at: row.get(0)?,
                        version: row.get::<_, i64>(1)? as u64,
                    })
                },
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    pub fn connect_integration(
        &self,
        org: OrgId,
        integration: IntegrationId,
        expected: ConnectionToken,
        observed_digits: Option<&str>,
    ) -> TransitionOutcome<ConnectOutcome> {
        let observed = observed_digits
            .map(|raw| raw.chars().filter(char::is_ascii_digit).collect::<String>())
            .filter(|digits| !digits.is_empty());
        let now = self.now();
        let integration_text = integration.to_string();
        self.write(move |conn| {
            transition_phone(
                conn,
                org,
                &integration_text,
                observed.as_deref(),
                now,
                ClaimMode::Connect,
                Some(expected),
            )
        })
    }

    pub fn phone_holder(
        &self,
        digits: &str,
        except: Option<IntegrationId>,
    ) -> TransitionOutcome<Option<Holder>> {
        let digits: String = digits.chars().filter(char::is_ascii_digit).collect();
        if digits.is_empty() {
            return Ok(None);
        }
        let except = except.map(|id| id.to_string());
        self.read(move |conn| find_holder(conn, &digits, except.as_deref()))
    }

    pub fn clear_pairing_rejection(
        &self,
        org: OrgId,
        integration: IntegrationId,
    ) -> TransitionOutcome<bool> {
        let now = self.now();
        let org_text = org.to_string();
        let integration_text = integration.to_string();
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
            let mut configuration = configuration_object(&current);
            let removed = configuration
                .as_object_mut()
                .is_some_and(|object| object.remove(PAIRING_REJECTION_FIELD).is_some());
            if !removed {
                return Ok(false);
            }
            persist_claim(
                conn,
                &org_text,
                &integration_text,
                Some(&configuration),
                None,
                now,
            )
        })
    }
}

#[derive(Clone, Copy)]
enum ClaimMode {
    ClaimOnly,
    Connect,
}

fn normalized_digits(raw: &str) -> TransitionOutcome<String> {
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return Err(StoreError::Domain(DomainError::Validation {
            field: "phone",
            reason: "the phone number has no digits".to_owned(),
        }));
    }
    Ok(digits)
}

fn transition_phone(
    conn: &Connection,
    org: OrgId,
    integration_text: &str,
    observed_digits: Option<&str>,
    now: i64,
    mode: ClaimMode,
    expected: Option<ConnectionToken>,
) -> TransitionOutcome<ConnectOutcome> {
    let org_text = org.to_string();
    let current: Option<(String, String, i64, u64)> = conn
        .query_row(
            "SELECT config_json, connection_state, updated_at, version
               FROM integrations WHERE org_id = ?1 AND id = ?2",
            params![&org_text, integration_text],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get::<_, i64>(3)? as u64,
                ))
            },
        )
        .optional()
        .map_err(StoreError::from)?;
    let Some((current, current_state, updated_at, version)) = current else {
        return Err(StoreError::Domain(DomainError::NotFound {
            entity: "integration",
            id: integration_text.to_owned(),
        }));
    };
    if let Some(expected) = expected
        && (updated_at != expected.updated_at || version != expected.version)
    {
        return Ok(ConnectOutcome::Stale);
    }
    let connect = matches!(mode, ClaimMode::Connect);
    let mut configuration = configuration_object(&current);
    let original_configuration = configuration.clone();
    let digits = match observed_digits {
        Some(digits) => Some(digits.to_owned()),
        None if connect => configuration
            .get(WHATSAPP_PHONE_FIELD)
            .and_then(Value::as_str)
            .map(|raw| raw.chars().filter(char::is_ascii_digit).collect::<String>())
            .filter(|digits| !digits.is_empty()),
        None => None,
    };
    let Some(digits) = digits else {
        if connect && current_state != "connected" {
            persist_claim(
                conn,
                &org_text,
                integration_text,
                None,
                Some("connected"),
                now,
            )?;
        }
        return Ok(ConnectOutcome::Connected(None));
    };
    if let Some(holder) = find_holder(conn, &digits, Some(integration_text))? {
        let rejection = PairingRejection::number_in_use(digits, now);
        let encoded = serde_json::to_value(&rejection).map_err(|error| {
            StoreError::Internal(format!("could not encode the pairing rejection: {error}"))
        })?;
        if let Some(object) = configuration.as_object_mut() {
            object.insert(PAIRING_REJECTION_FIELD.to_owned(), encoded);
        }
        persist_claim(
            conn,
            &org_text,
            integration_text,
            Some(&configuration),
            connect.then_some("disconnected"),
            now,
        )?;
        return Ok(ConnectOutcome::Connected(Some(ClaimOutcome::InUse {
            holder_org: holder.org,
            holder_integration: holder.integration,
            holder_agent: holder.agent,
            same_org: holder.org == org,
        })));
    }
    let already_claimed = configuration
        .get(WHATSAPP_PHONE_FIELD)
        .and_then(Value::as_str)
        == Some(digits.as_str());
    let has_rejection = configuration.get(PAIRING_REJECTION_FIELD).is_some();
    if already_claimed && !has_rejection {
        if connect
            && current_state != "connected"
            && let Err(error) = persist_claim(
                conn,
                &org_text,
                integration_text,
                None,
                Some("connected"),
                now,
            )
        {
            if is_unique_violation(&error) {
                return unique_conflict_in_use(
                    conn,
                    org,
                    integration_text,
                    &original_configuration,
                    &digits,
                    now,
                    connect,
                );
            }
            return Err(error);
        }
        return Ok(ConnectOutcome::Connected(Some(ClaimOutcome::Claimed {
            changed: false,
        })));
    }
    if let Some(object) = configuration.as_object_mut() {
        object.insert(
            WHATSAPP_PHONE_FIELD.to_owned(),
            Value::String(digits.clone()),
        );
        object.remove(PAIRING_REJECTION_FIELD);
    }
    match persist_claim(
        conn,
        &org_text,
        integration_text,
        Some(&configuration),
        connect.then_some("connected"),
        now,
    ) {
        Ok(_) => Ok(ConnectOutcome::Connected(Some(ClaimOutcome::Claimed {
            changed: true,
        }))),
        Err(error) if is_unique_violation(&error) => unique_conflict_in_use(
            conn,
            org,
            integration_text,
            &original_configuration,
            &digits,
            now,
            connect,
        ),
        Err(error) => Err(error),
    }
}

fn reject_connected_state(state: &str) -> TransitionOutcome<()> {
    if state.trim().eq_ignore_ascii_case("connected") {
        return Err(StoreError::Domain(DomainError::Validation {
            field: "connection_state",
            reason: "connected requires the guarded phone claim transition".to_owned(),
        }));
    }
    Ok(())
}

fn is_unique_violation(error: &StoreError) -> bool {
    matches!(
        error,
        StoreError::Sqlite(rusqlite::Error::SqliteFailure(failure, _))
            if failure.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE
                || failure.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY
    )
}

fn unique_conflict_in_use(
    conn: &Connection,
    org: OrgId,
    integration_text: &str,
    original_configuration: &Value,
    digits: &str,
    now: i64,
    connect: bool,
) -> TransitionOutcome<ConnectOutcome> {
    let holder = find_holder(conn, digits, Some(integration_text))?.ok_or_else(|| {
        StoreError::Internal("unique phone conflict without a connected holder".to_owned())
    })?;
    let mut configuration = original_configuration.clone();
    let rejection = PairingRejection::number_in_use(digits, now);
    let encoded = serde_json::to_value(&rejection).map_err(|error| {
        StoreError::Internal(format!("could not encode the pairing rejection: {error}"))
    })?;
    if let Some(object) = configuration.as_object_mut() {
        object.insert(PAIRING_REJECTION_FIELD.to_owned(), encoded);
    }
    let org_text = org.to_string();
    persist_claim(
        conn,
        &org_text,
        integration_text,
        Some(&configuration),
        connect.then_some("disconnected"),
        now,
    )?;
    Ok(ConnectOutcome::Connected(Some(ClaimOutcome::InUse {
        holder_org: holder.org,
        holder_integration: holder.integration,
        holder_agent: holder.agent,
        same_org: holder.org == org,
    })))
}

fn configuration_object(raw: &str) -> Value {
    let parsed: Value =
        serde_json::from_str(raw).unwrap_or_else(|_| Value::Object(Default::default()));
    if parsed.is_object() {
        parsed
    } else {
        Value::Object(Default::default())
    }
}

fn persist_claim(
    conn: &Connection,
    org: &str,
    integration: &str,
    configuration: Option<&Value>,
    connection_state: Option<&str>,
    now: i64,
) -> TransitionOutcome<bool> {
    let changed = match (configuration, connection_state) {
        (Some(configuration), Some(state)) => conn.execute(
            "UPDATE integrations SET config_json = ?3, connection_state = ?4,
                    updated_at = CASE WHEN updated_at >= ?5 THEN updated_at + 1 ELSE ?5 END
              WHERE org_id = ?1 AND id = ?2",
            params![org, integration, configuration.to_string(), state, now],
        ),
        (Some(configuration), None) => conn.execute(
            "UPDATE integrations SET config_json = ?3,
                    updated_at = CASE WHEN updated_at >= ?4 THEN updated_at + 1 ELSE ?4 END
              WHERE org_id = ?1 AND id = ?2",
            params![org, integration, configuration.to_string(), now],
        ),
        (None, Some(state)) => conn.execute(
            "UPDATE integrations SET connection_state = ?3,
                    updated_at = CASE WHEN updated_at >= ?4 THEN updated_at + 1 ELSE ?4 END
              WHERE org_id = ?1 AND id = ?2",
            params![org, integration, state, now],
        ),
        (None, None) => return Ok(false),
    }
    .map_err(StoreError::from)?;
    Ok(changed > 0)
}

fn find_holder(
    conn: &Connection,
    digits: &str,
    except: Option<&str>,
) -> TransitionOutcome<Option<Holder>> {
    let found = conn
        .query_row(
            "SELECT i.org_id, i.id, a.id, a.name, a.slug NOT IN (?3, ?4)
             FROM integrations i
             JOIN agents a ON a.org_id = i.org_id AND a.id = i.agent_id
             WHERE i.kind = 'whatsapp'
               AND i.status <> 'archived'
               AND i.connection_state = 'connected'
               AND CASE
                       WHEN json_valid(i.config_json)
                       THEN CASE
                           WHEN json_type(i.config_json, '$.phone') = 'text'
                           THEN NULLIF(trim(json_extract(i.config_json, '$.phone')), '')
                       END
                   END = ?1
               AND (?2 IS NULL OR i.id <> ?2)
             ORDER BY i.org_id, i.id
             LIMIT 1",
            params![
                digits,
                except,
                RESERVED_AGENT_SLUGS[0],
                RESERVED_AGENT_SLUGS[1]
            ],
            |row| {
                Ok((
                    column_id::<OrgId>(row, 0)?,
                    column_id::<IntegrationId>(row, 1)?,
                    column_id::<AgentId>(row, 2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, bool>(4)?,
                ))
            },
        )
        .optional()
        .map_err(StoreError::from)?;
    Ok(
        found.map(|(org, integration, agent, agent_name, has_assistant)| {
            let (agent, agent_name) = if has_assistant {
                (Some(agent), Some(agent_name))
            } else {
                (None, None)
            };
            Holder {
                org,
                integration,
                agent,
                agent_name,
            }
        }),
    )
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
