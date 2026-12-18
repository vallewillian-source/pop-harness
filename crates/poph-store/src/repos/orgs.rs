use poph_types::{DomainError, OrgId};
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::model::{NewOrg, Org, OrgChange, Page, Status};
use crate::repos::{column_id, column_status, column_u64};

const COLUMNS: &str =
    "id, name, slug, status, config_json, version, created_at, updated_at, external_tenant_id";

pub struct Orgs<'a>(pub(crate) &'a Store);

impl Orgs<'_> {
    pub fn create(&self, fresh: NewOrg) -> TransitionOutcome<Org> {
        self.create_with_external_tenant(fresh, None)
    }

    pub fn create_with_external_tenant(
        &self,
        fresh: NewOrg,
        external_tenant_id: Option<String>,
    ) -> TransitionOutcome<Org> {
        let id = OrgId::generate();
        let now = self.0.now();
        let config_json = if fresh.config_json.trim().is_empty() {
            "{}".to_owned()
        } else {
            fresh.config_json
        };
        let text_id = id.to_string();
        self.0.write(move |conn| {
            if let Some(tenant) = external_tenant_id.as_deref() {
                ensure_tenant_is_free(conn, tenant, None)?;
            }
            conn.execute(
                "INSERT INTO orgs (id, name, slug, status, config_json, version, created_at, updated_at, external_tenant_id)
                 VALUES (?1, ?2, ?3, 'active', ?4, 1, ?5, ?5, ?6)",
                params![text_id, fresh.name, fresh.slug, config_json, now, external_tenant_id],
            )
            .map_err(|error| StoreError::from_write("slug", error))?;
            Ok(())
        })?;
        self.get(id)
    }

    pub fn get(&self, id: OrgId) -> TransitionOutcome<Org> {
        let text = id.to_string();
        let found = self.0.read(move |conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS} FROM orgs WHERE id = ?1"),
                params![text],
                row,
            )
            .optional()
            .map_err(StoreError::from)
        })?;
        super::require(found, "org", &id.to_string())
    }

    pub fn by_slug(&self, slug: &str) -> TransitionOutcome<Org> {
        let procurado = slug.to_owned();
        let filter = procurado.clone();
        let found = self.0.read(move |conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS} FROM orgs WHERE slug = ?1"),
                params![procurado],
                row,
            )
            .optional()
            .map_err(StoreError::from)
        })?;
        super::require(found, "org", &slug_for_id(filter))
    }

    pub fn by_external_tenant(&self, external_tenant_id: &str) -> TransitionOutcome<Option<Org>> {
        let wanted = external_tenant_id.to_owned();
        self.0.read(move |conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS} FROM orgs WHERE external_tenant_id = ?1"),
                params![wanted],
                row,
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    pub fn list(&self, page: Page) -> TransitionOutcome<Vec<Org>> {
        let after = page.after.map(|id| id.to_string());
        let limit = i64::from(page.limit);
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS} FROM orgs
                 WHERE (?1 IS NULL OR id > ?1)
                 ORDER BY id LIMIT ?2"
            ))?;
            let rows = statement.query_map(params![after, limit], row)?;
            let mut orgs = Vec::new();
            for row in rows {
                orgs.push(row?);
            }
            Ok(orgs)
        })
    }

    pub fn update(&self, id: OrgId, expected: u64, change: OrgChange) -> TransitionOutcome<Org> {
        self.update_with_external_tenant(id, expected, change, None)
    }

    pub fn update_with_external_tenant(
        &self,
        id: OrgId,
        expected: u64,
        change: OrgChange,
        external_tenant_id: Option<String>,
    ) -> TransitionOutcome<Org> {
        let now = self.0.now();
        let text_id = id.to_string();
        let status = change.status.map(Status::as_text);
        let expected_i64 = expected as i64;
        let effect = self.0.write(move |conn| {
            if let Some(tenant) = external_tenant_id.as_deref() {
                ensure_tenant_is_free(conn, tenant, Some(text_id.as_str()))?;
            }
            conn.execute(
                "UPDATE orgs
                    SET name = COALESCE(?3, name),
                        status = COALESCE(?4, status),
                        config_json = COALESCE(?5, config_json),
                        external_tenant_id = COALESCE(?7, external_tenant_id),
                        version = version + 1,
                        updated_at = ?6
                  WHERE id = ?1 AND version = ?2",
                params![
                    text_id,
                    expected_i64,
                    change.name,
                    status,
                    change.config_json,
                    now,
                    external_tenant_id
                ],
            )
            .map_err(|error| StoreError::from_write("slug", error))
        })?;
        if effect == 0 {
            return Err(org_conflict(self.0, id, expected));
        }
        self.get(id)
    }

    pub fn delete(&self, id: OrgId) -> TransitionOutcome<()> {
        let text = id.to_string();
        let checked = text.clone();
        let deleted = self.0.write(move |conn| {
            let agents: i64 = conn
                .query_row(
                    "SELECT count(*) FROM agents WHERE org_id = ?1 AND slug NOT IN (?2, ?3)",
                    params![
                        checked,
                        super::agents::RESERVED_AGENT_SLUGS[0],
                        super::agents::RESERVED_AGENT_SLUGS[1]
                    ],
                    |row| row.get(0),
                )
                .map_err(StoreError::from)?;
            if agents > 0 {
                return Err(StoreError::Domain(poph_types::DomainError::Conflict {
                    entity: "org",
                    id: checked.clone(),
                    reason: format!(
                        "{agents} agent(s) in the org; delete the agents first, or confirm with --force"
                    ),
                }));
            }
            conn.execute("DELETE FROM orgs WHERE id = ?1", params![checked])
                .map_err(StoreError::from)
        })?;
        if deleted == 0 {
            return Err(StoreError::Domain(poph_types::DomainError::NotFound {
                entity: "org",
                id: id.to_string(),
            }));
        }
        Ok(())
    }

    pub fn delete_forced(&self, id: OrgId) -> TransitionOutcome<u64> {
        let text = id.to_string();
        let checked = text.clone();
        let (deleted, agents) = self.0.write(move |conn| {
            let agents: i64 = conn
                .query_row(
                    "SELECT count(*) FROM agents WHERE org_id = ?1 AND slug NOT IN (?2, ?3)",
                    params![
                        checked,
                        super::agents::RESERVED_AGENT_SLUGS[0],
                        super::agents::RESERVED_AGENT_SLUGS[1]
                    ],
                    |row| row.get(0),
                )
                .map_err(StoreError::from)?;
            let deleted = conn
                .execute("DELETE FROM orgs WHERE id = ?1", params![checked])
                .map_err(StoreError::from)?;
            Ok((deleted, agents))
        })?;
        if deleted == 0 {
            return Err(StoreError::Domain(poph_types::DomainError::NotFound {
                entity: "org",
                id: text,
            }));
        }
        Ok(agents.max(0) as u64)
    }
}

fn ensure_tenant_is_free(
    conn: &rusqlite::Connection,
    tenant: &str,
    ignore: Option<&str>,
) -> TransitionOutcome<()> {
    let taken: Option<String> = conn
        .query_row(
            "SELECT id FROM orgs WHERE external_tenant_id = ?1 AND (?2 IS NULL OR id <> ?2)",
            params![tenant, ignore],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    if taken.is_some() {
        return Err(StoreError::Domain(DomainError::Conflict {
            entity: "org",
            id: tenant.to_owned(),
            reason: "external tenant id already in use".to_owned(),
        }));
    }
    Ok(())
}

fn org_conflict(store: &Store, id: OrgId, expected: u64) -> StoreError {
    let text = id.to_string();
    let current: Result<Option<i64>, _> = store.read({
        let text = text.clone();
        move |conn| {
            conn.query_row(
                "SELECT version FROM orgs WHERE id = ?1",
                params![text],
                |row| row.get(0),
            )
            .optional()
            .map_err(StoreError::from)
        }
    });
    match current {
        Ok(Some(current)) => StoreError::Domain(poph_types::DomainError::VersionConflict {
            entity: "org",
            id: text,
            expected,
            current: current.max(0) as u64,
        }),
        _ => StoreError::Domain(poph_types::DomainError::NotFound {
            entity: "org",
            id: text,
        }),
    }
}

fn slug_for_id(slug: String) -> String {
    format!("slug `{slug}`")
}

fn row(row: &Row<'_>) -> rusqlite::Result<Org> {
    Ok(Org {
        id: column_id(row, 0)?,
        name: row.get(1)?,
        slug: row.get(2)?,
        status: column_status(row, 3)?,
        config_json: row.get(4)?,
        version: column_u64(row, 5)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
        external_tenant_id: row.get(8)?,
    })
}
