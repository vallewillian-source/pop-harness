use poph_types::{DomainError, OrgId};
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::model::{ExternalActions, NewOrgMcpSettings, OrgMcpSettings};
use crate::repos::{column_id, column_u64};

const COLUMNS: &str = "org_id, enabled, toolsets_json, external_actions, version, updated_at";

pub struct McpSettings<'a>(pub(crate) &'a Store);

impl McpSettings<'_> {
    pub fn get(&self, org: OrgId) -> TransitionOutcome<Option<OrgMcpSettings>> {
        let text_org = org.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS} FROM org_mcp_settings WHERE org_id = ?1"),
                params![text_org],
                row,
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    pub fn upsert(
        &self,
        org: OrgId,
        fresh: NewOrgMcpSettings,
        expected_version: u64,
    ) -> TransitionOutcome<OrgMcpSettings> {
        let now = self.0.now();
        let text_org = org.to_string();
        let entity = "org mcp settings";
        let toolsets_json = if fresh.toolsets_json.trim().is_empty() {
            "[]".to_owned()
        } else {
            fresh.toolsets_json
        };
        let enabled = i64::from(fresh.enabled);
        let external_actions = fresh.external_actions.as_text();
        self.0.write(move |conn| {
            let current: Option<i64> = conn
                .query_row(
                    "SELECT version FROM org_mcp_settings WHERE org_id = ?1",
                    params![text_org],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            match current {
                Some(version) => {
                    let current = version.max(0) as u64;
                    if current != expected_version {
                        return Err(StoreError::Domain(DomainError::VersionConflict {
                            entity,
                            id: text_org,
                            expected: expected_version,
                            current,
                        }));
                    }
                    conn.execute(
                        "UPDATE org_mcp_settings
                            SET enabled = ?2, toolsets_json = ?3, external_actions = ?4,
                                version = version + 1, updated_at = ?5
                          WHERE org_id = ?1",
                        params![text_org, enabled, toolsets_json, external_actions, now],
                    )
                    .map_err(StoreError::from)?;
                }
                None => {
                    if expected_version != 0 {
                        return Err(StoreError::Domain(DomainError::VersionConflict {
                            entity,
                            id: text_org,
                            expected: expected_version,
                            current: 0,
                        }));
                    }
                    let exists: Option<i64> = conn
                        .query_row(
                            "SELECT 1 FROM orgs WHERE id = ?1",
                            params![text_org],
                            |row| row.get(0),
                        )
                        .optional()
                        .map_err(StoreError::from)?;
                    if exists.is_none() {
                        return Err(StoreError::Domain(DomainError::NotFound {
                            entity: "org",
                            id: text_org,
                        }));
                    }
                    conn.execute(
                        "INSERT INTO org_mcp_settings
                            (org_id, enabled, toolsets_json, external_actions, version, updated_at)
                         VALUES (?1, ?2, ?3, ?4, 1, ?5)",
                        params![text_org, enabled, toolsets_json, external_actions, now],
                    )
                    .map_err(StoreError::from)?;
                }
            }
            Ok(())
        })?;
        match self.get(org)? {
            Some(settings) => Ok(settings),
            None => Err(StoreError::Internal(format!(
                "org mcp settings for {org} disappeared after the write"
            ))),
        }
    }
}

fn row(row: &Row<'_>) -> rusqlite::Result<OrgMcpSettings> {
    let external_actions_text: String = row.get(3)?;
    Ok(OrgMcpSettings {
        org_id: column_id(row, 0)?,
        enabled: row.get::<_, i64>(1)? != 0,
        toolsets_json: row.get(2)?,
        external_actions: ExternalActions::from_text(&external_actions_text).ok_or_else(|| {
            rusqlite::Error::FromSqlConversionFailure(
                3,
                rusqlite::types::Type::Text,
                Box::new(StoreError::Internal(format!(
                    "unknown external action policy in the database: `{external_actions_text}`"
                ))),
            )
        })?,
        version: column_u64(row, 4)?,
        updated_at: row.get(5)?,
    })
}
