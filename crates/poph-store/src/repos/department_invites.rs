use poph_types::{DepartmentId, DepartmentInviteId, DomainError, OrgId};
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::repos::{belongs, column_id};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepartmentInvite {
    pub id: DepartmentInviteId,
    pub department_id: DepartmentId,
    pub department_name: String,
    pub actor_id: String,
    pub invited_by: String,
    pub created_at: i64,
}

const COLUMNS: &str = "i.id, i.department_id, d.name, i.actor_id, i.invited_by, i.created_at";

pub struct DepartmentInvites<'a>(pub(crate) &'a Store);

impl DepartmentInvites<'_> {
    pub fn for_actor(&self, org: OrgId, actor: &str) -> TransitionOutcome<Vec<DepartmentInvite>> {
        let text_org = org.to_string();
        let actor = actor.to_owned();
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS}
                   FROM department_invites i
                   JOIN departments d ON d.org_id = i.org_id AND d.id = i.department_id
                  WHERE i.org_id = ?1 AND i.actor_id = ?2
                  ORDER BY i.created_at, i.id"
            ))?;
            let rows = statement.query_map(params![text_org, actor], invite_row)?;
            let mut invites = Vec::new();
            for invite in rows {
                invites.push(invite?);
            }
            Ok(invites)
        })
    }

    pub fn for_department(
        &self,
        org: OrgId,
        department: DepartmentId,
    ) -> TransitionOutcome<Vec<DepartmentInvite>> {
        let text_org = org.to_string();
        let text_department = department.to_string();
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS}
                   FROM department_invites i
                   JOIN departments d ON d.org_id = i.org_id AND d.id = i.department_id
                  WHERE i.org_id = ?1 AND i.department_id = ?2
                  ORDER BY i.created_at, i.id"
            ))?;
            let rows = statement.query_map(params![text_org, text_department], invite_row)?;
            let mut invites = Vec::new();
            for invite in rows {
                invites.push(invite?);
            }
            Ok(invites)
        })
    }

    pub fn find(
        &self,
        org: OrgId,
        id: DepartmentInviteId,
    ) -> TransitionOutcome<Option<DepartmentInvite>> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                &format!(
                    "SELECT {COLUMNS}
                       FROM department_invites i
                       JOIN departments d ON d.org_id = i.org_id AND d.id = i.department_id
                      WHERE i.org_id = ?1 AND i.id = ?2"
                ),
                params![text_org, text_id],
                invite_row,
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    pub fn create(
        &self,
        org: OrgId,
        department: DepartmentId,
        actor: &str,
        invited_by: &str,
    ) -> TransitionOutcome<DepartmentInvite> {
        let id = DepartmentInviteId::generate();
        let now = self.0.now();
        let text_org = org.to_string();
        let text_department = department.to_string();
        let text_id = id.to_string();
        let actor = actor.to_owned();
        let invited_by = invited_by.to_owned();
        self.0.write(move |conn| {
            belongs(
                conn,
                "departments",
                "department",
                &text_org,
                &text_department,
            )?;
            super::actor_offboarding::require_active(conn, &text_org, &actor)?;
            let member: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM department_memberships
                      WHERE org_id = ?1 AND department_id = ?2 AND actor_id = ?3",
                    params![text_org, text_department, actor],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            if member.is_some() {
                return Err(duplicate(
                    &actor,
                    "the actor already belongs to the department",
                ));
            }
            let pending: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM department_invites
                      WHERE org_id = ?1 AND department_id = ?2 AND actor_id = ?3",
                    params![text_org, text_department, actor],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            if pending.is_some() {
                return Err(duplicate(&actor, "the actor already has a pending invite"));
            }
            conn.execute(
                "INSERT INTO department_invites
                    (id, org_id, department_id, actor_id, invited_by, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![text_id, text_org, text_department, actor, invited_by, now],
            )
            .map_err(|error| StoreError::from_write("actor_id", error))?;
            Ok(())
        })?;
        let invite = self.find(org, id)?.ok_or_else(|| {
            StoreError::Domain(DomainError::NotFound {
                entity: "department invite",
                id: id.to_string(),
            })
        })?;
        Ok(invite)
    }

    pub fn accept(&self, org: OrgId, invite: &DepartmentInvite) -> TransitionOutcome<()> {
        let text_org = org.to_string();
        let text_id = invite.id.to_string();
        let text_department = invite.department_id.to_string();
        let actor = invite.actor_id.clone();
        self.0.write(move |conn| {
            let pending: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM department_invites WHERE org_id = ?1 AND id = ?2",
                    params![text_org, text_id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            if pending.is_none() {
                return Err(StoreError::Domain(DomainError::NotFound {
                    entity: "department invite",
                    id: text_id,
                }));
            }
            conn.execute(
                "INSERT OR IGNORE INTO department_memberships (org_id, department_id, actor_id)
                 VALUES (?1, ?2, ?3)",
                params![text_org, text_department, actor],
            )
            .map_err(|error| StoreError::from_write("actor_id", error))?;
            conn.execute(
                "DELETE FROM department_invites WHERE org_id = ?1 AND id = ?2",
                params![text_org, text_id],
            )
            .map_err(StoreError::from)?;
            Ok(())
        })
    }

    pub fn decline(&self, org: OrgId, id: DepartmentInviteId) -> TransitionOutcome<()> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let deleted = self.0.write(move |conn| {
            conn.execute(
                "DELETE FROM department_invites WHERE org_id = ?1 AND id = ?2",
                params![text_org, text_id],
            )
            .map_err(StoreError::from)
        })?;
        if deleted == 0 {
            return Err(StoreError::Domain(DomainError::NotFound {
                entity: "department invite",
                id: id.to_string(),
            }));
        }
        Ok(())
    }

    pub fn revoke(
        &self,
        org: OrgId,
        department: DepartmentId,
        id: DepartmentInviteId,
    ) -> TransitionOutcome<()> {
        let text_org = org.to_string();
        let text_department = department.to_string();
        let text_id = id.to_string();
        let deleted = self.0.write(move |conn| {
            conn.execute(
                "DELETE FROM department_invites
                  WHERE org_id = ?1 AND department_id = ?2 AND id = ?3",
                params![text_org, text_department, text_id],
            )
            .map_err(StoreError::from)
        })?;
        if deleted == 0 {
            return Err(StoreError::Domain(DomainError::NotFound {
                entity: "department invite",
                id: id.to_string(),
            }));
        }
        Ok(())
    }
}

fn duplicate(actor: &str, reason: &str) -> StoreError {
    StoreError::Domain(DomainError::Conflict {
        entity: "department invite",
        id: actor.to_owned(),
        reason: reason.to_owned(),
    })
}

fn invite_row(row: &Row<'_>) -> rusqlite::Result<DepartmentInvite> {
    Ok(DepartmentInvite {
        id: column_id(row, 0)?,
        department_id: column_id(row, 1)?,
        department_name: row.get(2)?,
        actor_id: row.get(3)?,
        invited_by: row.get(4)?,
        created_at: row.get(5)?,
    })
}
