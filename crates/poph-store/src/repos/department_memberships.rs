use poph_types::{DepartmentId, OrgId};
use rusqlite::params;

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::model::Page;
use crate::repos::{belongs, column_id};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepartmentMembers {
    pub department_id: DepartmentId,
    pub actor_ids: Vec<String>,
}

pub type MemberEntry = (DepartmentId, String, String);

pub struct DepartmentMemberships<'a>(pub(crate) &'a Store);

impl DepartmentMemberships<'_> {
    pub fn departments_of(&self, org: OrgId, actor: &str) -> TransitionOutcome<Vec<DepartmentId>> {
        let text_org = org.to_string();
        let actor = actor.to_owned();
        self.0.read(move |conn| {
            let mut statement = conn.prepare(
                "SELECT department_id FROM department_memberships
                  WHERE org_id = ?1 AND actor_id = ?2
                  ORDER BY department_id",
            )?;
            let rows = statement.query_map(params![text_org, actor], |row| {
                column_id::<DepartmentId>(row, 0)
            })?;
            let mut departments = Vec::new();
            for row in rows {
                departments.push(row?);
            }
            Ok(departments)
        })
    }

    pub fn list(&self, org: OrgId, page: Page) -> TransitionOutcome<Vec<DepartmentMembers>> {
        let text_org = org.to_string();
        let after = page.after.map(|id| id.to_string());
        let limit = i64::from(page.limit);
        self.0.read(move |conn| {
            let mut departments = conn.prepare(
                "SELECT id FROM departments
                  WHERE org_id = ?1 AND (?2 IS NULL OR id > ?2)
                  ORDER BY id LIMIT ?3",
            )?;
            let rows = departments.query_map(params![text_org, after, limit], |row| {
                column_id::<DepartmentId>(row, 0)
            })?;
            let mut groups = Vec::new();
            for row in rows {
                let department_id = row?;
                let mut members = conn.prepare(
                    "SELECT actor_id FROM department_memberships
                      WHERE org_id = ?1 AND department_id = ?2
                      ORDER BY actor_id",
                )?;
                let actors = members
                    .query_map(params![&text_org, department_id.to_string()], |row| {
                        row.get::<_, String>(0)
                    })?;
                let mut actor_ids = Vec::new();
                for actor in actors {
                    actor_ids.push(actor?);
                }
                groups.push(DepartmentMembers {
                    department_id,
                    actor_ids,
                });
            }
            Ok(groups)
        })
    }

    pub fn list_query(
        &self,
        org: OrgId,
        search: Option<&str>,
        limit: u32,
    ) -> TransitionOutcome<(Vec<MemberEntry>, u64)> {
        let text_org = org.to_string();
        let search = search.map(|text| text.trim().to_lowercase());
        let limit = i64::from(limit.clamp(1, 20));
        let condition = "m.org_id = ?1
            AND (?2 IS NULL OR instr(lower(d.name), ?2) > 0
                 OR instr(lower(m.actor_id), ?2) > 0)";
        let count_sql = format!(
            "SELECT COUNT(*) FROM department_memberships m
               JOIN departments d ON d.org_id = m.org_id AND d.id = m.department_id
              WHERE {condition}"
        );
        let list_sql = format!(
            "SELECT m.department_id, d.name, m.actor_id
               FROM department_memberships m
               JOIN departments d ON d.org_id = m.org_id AND d.id = m.department_id
              WHERE {condition}
              ORDER BY m.actor_id, m.department_id LIMIT ?3"
        );
        self.0.read(move |conn| {
            let total: i64 = conn
                .query_row(&count_sql, params![text_org, search], |row| row.get(0))
                .map_err(StoreError::from)?;
            let mut statement = conn.prepare(&list_sql)?;
            let rows = statement.query_map(params![text_org, search, limit], |row| {
                Ok((
                    column_id::<DepartmentId>(row, 0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?;
            let mut entries = Vec::new();
            for entry in rows {
                entries.push(entry?);
            }
            Ok((entries, u64::try_from(total).unwrap_or(0)))
        })
    }

    pub fn replace(
        &self,
        org: OrgId,
        department: DepartmentId,
        actors: &[String],
    ) -> TransitionOutcome<DepartmentMembers> {
        let mut actor_ids: Vec<String> = actors
            .iter()
            .map(|actor| actor.trim().to_owned())
            .filter(|actor| !actor.is_empty())
            .collect();
        actor_ids.sort();
        actor_ids.dedup();
        let text_org = org.to_string();
        let text_department = department.to_string();
        let for_write = actor_ids.clone();
        self.0.write(move |conn| {
            belongs(
                conn,
                "departments",
                "department",
                &text_org,
                &text_department,
            )?;
            for actor in &for_write {
                super::actor_offboarding::require_active(conn, &text_org, actor)?;
            }
            conn.execute(
                "DELETE FROM department_memberships WHERE org_id = ?1 AND department_id = ?2",
                params![text_org, text_department],
            )
            .map_err(StoreError::from)?;
            for actor in &for_write {
                conn.execute(
                    "INSERT INTO department_memberships (org_id, department_id, actor_id)
                     VALUES (?1, ?2, ?3)",
                    params![text_org, text_department, actor],
                )
                .map_err(StoreError::from)?;
            }
            Ok(())
        })?;
        Ok(DepartmentMembers {
            department_id: department,
            actor_ids,
        })
    }
}
