use poph_types::{DomainError, OrgId};
use rusqlite::{Connection, OptionalExtension, params};

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::repos::org_events::{
    EVENT_ASSIGNMENT_CHANGED, EVENT_CONVERSATION_UPDATED, write as write_org_event,
};

const EVENT_INTEGRATION_UPDATED: &str = "integration.updated";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OffboardingState {
    pub cutoff_at: i64,
    pub inactive_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActorOffboardingReceipt {
    pub event_id: String,
    pub org_id: OrgId,
    pub actor_id: String,
    pub cutoff_at: i64,
    pub applied: bool,
    pub memberships_removed: u64,
    pub invites_expired: u64,
    pub push_removed: u64,
    pub conversations_unassigned: u64,
}

pub struct ActorOffboarding<'a>(pub(crate) &'a Store);

impl ActorOffboarding<'_> {
    pub fn state(&self, org: OrgId, actor_id: &str) -> TransitionOutcome<Option<OffboardingState>> {
        let text_org = org.to_string();
        let actor_id = actor_id.to_owned();
        self.0.read(move |conn| {
            conn.query_row(
                "SELECT cutoff_at, inactive_at FROM actor_offboarding_state
                  WHERE org_id = ?1 AND actor_id = ?2",
                params![text_org, actor_id],
                |row| {
                    Ok(OffboardingState {
                        cutoff_at: row.get(0)?,
                        inactive_at: row.get(1)?,
                    })
                },
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    pub fn cutoff_at(&self, org: OrgId, actor_id: &str) -> TransitionOutcome<Option<i64>> {
        Ok(self.state(org, actor_id)?.map(|state| state.cutoff_at))
    }

    pub fn reactivate(
        &self,
        org: OrgId,
        actor_id: &str,
        issued_at: i64,
    ) -> TransitionOutcome<bool> {
        let text_org = org.to_string();
        let actor_id = actor_id.to_owned();
        let now = self.0.now();
        self.0.write(move |conn| {
            conn.execute(
                "UPDATE actor_offboarding_state
                    SET inactive_at = NULL, updated_at = ?3
                  WHERE org_id = ?1 AND actor_id = ?2
                    AND inactive_at IS NOT NULL AND cutoff_at <= ?4",
                params![text_org, actor_id, now, issued_at],
            )
            .map(|changed| changed > 0)
            .map_err(StoreError::from)
        })
    }

    pub fn apply(
        &self,
        org: OrgId,
        event_id: &str,
        actor_id: &str,
        cutoff_at: i64,
    ) -> TransitionOutcome<ActorOffboardingReceipt> {
        let text_org = org.to_string();
        let event_id = event_id.to_owned();
        let actor_id = actor_id.to_owned();
        let now = self.0.now();
        self.0.write(move |conn| {
            if let Some(receipt) = receipt_by_event(conn, &event_id)? {
                if receipt.org_id != org
                    || receipt.actor_id != actor_id
                    || receipt.cutoff_at != cutoff_at
                {
                    return Err(conflict(
                        &event_id,
                        "the event_id was already used by another offboarding request",
                    ));
                }
                return Ok(receipt);
            }
            let stored = stored_cutoff(conn, &text_org, &actor_id)?;
            if stored.is_some_and(|stored| cutoff_at <= stored) {
                return Err(conflict(
                    &event_id,
                    "the cutoff is not newer than the cutoff already stored for the actor",
                ));
            }
            conn.execute(
                "INSERT INTO actor_offboarding_state
                    (org_id, actor_id, cutoff_at, inactive_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (org_id, actor_id) DO UPDATE SET
                    cutoff_at = excluded.cutoff_at,
                    inactive_at = excluded.inactive_at,
                    updated_at = excluded.updated_at",
                params![text_org, actor_id, cutoff_at, now, now],
            )
            .map_err(StoreError::from)?;
            let memberships_removed = u64::try_from(
                conn.execute(
                    "DELETE FROM department_memberships WHERE org_id = ?1 AND actor_id = ?2",
                    params![text_org, actor_id],
                )
                .map_err(StoreError::from)?,
            )
            .unwrap_or(0);
            let invites_expired = u64::try_from(
                conn.execute(
                    "DELETE FROM department_invites WHERE org_id = ?1 AND actor_id = ?2",
                    params![text_org, actor_id],
                )
                .map_err(StoreError::from)?,
            )
            .unwrap_or(0);
            let push_removed = u64::try_from(
                conn.execute(
                    "DELETE FROM push_subscriptions WHERE org_id = ?1 AND actor_id = ?2",
                    params![text_org, actor_id],
                )
                .map_err(StoreError::from)?,
            )
            .unwrap_or(0);
            release_integrations(conn, &text_org, &actor_id, &event_id, now)?;
            let conversations_unassigned =
                unassign_conversations(conn, &text_org, &actor_id, &event_id, now)?;
            conn.execute(
                "INSERT INTO actor_offboarding_events
                    (event_id, org_id, actor_id, cutoff_at, memberships_removed, invites_expired,
                     push_removed, conversations_unassigned, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    event_id,
                    text_org,
                    actor_id,
                    cutoff_at,
                    i64::try_from(memberships_removed).unwrap_or(i64::MAX),
                    i64::try_from(invites_expired).unwrap_or(i64::MAX),
                    i64::try_from(push_removed).unwrap_or(i64::MAX),
                    i64::try_from(conversations_unassigned).unwrap_or(i64::MAX),
                    now
                ],
            )
            .map_err(StoreError::from)?;
            Ok(ActorOffboardingReceipt {
                event_id,
                org_id: org,
                actor_id,
                cutoff_at,
                applied: true,
                memberships_removed,
                invites_expired,
                push_removed,
                conversations_unassigned,
            })
        })
    }
}

fn receipt_by_event(
    conn: &Connection,
    event_id: &str,
) -> TransitionOutcome<Option<ActorOffboardingReceipt>> {
    conn.query_row(
        "SELECT org_id, actor_id, cutoff_at, memberships_removed, invites_expired,
                push_removed, conversations_unassigned
           FROM actor_offboarding_events WHERE event_id = ?1",
        params![event_id],
        |row| {
            let text_org: String = row.get(0)?;
            let org = text_org.parse().map_err(|error: DomainError| {
                rusqlite::Error::FromSqlConversionFailure(
                    0,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })?;
            Ok(ActorOffboardingReceipt {
                event_id: event_id.to_owned(),
                org_id: org,
                actor_id: row.get(1)?,
                cutoff_at: row.get(2)?,
                applied: false,
                memberships_removed: row.get::<_, i64>(3)?.max(0) as u64,
                invites_expired: row.get::<_, i64>(4)?.max(0) as u64,
                push_removed: row.get::<_, i64>(5)?.max(0) as u64,
                conversations_unassigned: row.get::<_, i64>(6)?.max(0) as u64,
            })
        },
    )
    .optional()
    .map_err(StoreError::from)
}

fn stored_cutoff(conn: &Connection, org: &str, actor_id: &str) -> TransitionOutcome<Option<i64>> {
    conn.query_row(
        "SELECT cutoff_at FROM actor_offboarding_state WHERE org_id = ?1 AND actor_id = ?2",
        params![org, actor_id],
        |row| row.get(0),
    )
    .optional()
    .map_err(StoreError::from)
}

fn release_integrations(
    conn: &Connection,
    org: &str,
    actor_id: &str,
    event_id: &str,
    now: i64,
) -> TransitionOutcome<u64> {
    let mut statement = conn
        .prepare(
            "SELECT id FROM integrations
              WHERE org_id = ?1 AND owner_actor_id = ?2
              ORDER BY id",
        )
        .map_err(StoreError::from)?;
    let rows = statement
        .query_map(params![org, actor_id], |row| row.get::<_, String>(0))
        .map_err(StoreError::from)?;
    let mut targets = Vec::new();
    for row in rows {
        targets.push(row.map_err(StoreError::from)?);
    }
    drop(statement);
    let mut released = 0_u64;
    for integration_id in targets {
        let changed = conn
            .execute(
                "UPDATE integrations
                    SET owner_actor_id = NULL,
                        version = version + 1,
                        updated_at = ?3
                  WHERE org_id = ?1 AND id = ?2 AND owner_actor_id = ?4",
                params![org, integration_id, now, actor_id],
            )
            .map_err(StoreError::from)?;
        if changed == 0 {
            continue;
        }
        released += 1;
        let detail = serde_json::json!({
            "owner_actor_id": null,
            "previous_owner_actor_id": actor_id,
            "event_id": event_id,
        })
        .to_string();
        conn.execute(
            "INSERT INTO audit_log
                (id, org_id, actor_kind, actor_id, action, entity, entity_id, detail_json,
                 created_at)
             VALUES (?1, ?2, 'system', NULL, 'integration.owner_released', 'integration', ?3, ?4, ?5)",
            params![
                poph_types::AuditId::generate().to_string(),
                org,
                integration_id,
                detail,
                now
            ],
        )
        .map_err(StoreError::from)?;
        let event_detail = serde_json::json!({
            "integration_id": &integration_id,
            "owner_kind": "none",
            "owner_actor_id": null,
            "previous_owner_actor_id": actor_id,
            "event_id": event_id,
        })
        .to_string();
        write_org_event(
            conn,
            org,
            None,
            EVENT_INTEGRATION_UPDATED,
            &event_detail,
            now,
        )?;
    }
    Ok(released)
}

fn unassign_conversations(
    conn: &Connection,
    org: &str,
    actor_id: &str,
    event_id: &str,
    now: i64,
) -> TransitionOutcome<u64> {
    let mut statement = conn
        .prepare(
            "SELECT id, status FROM conversations
              WHERE org_id = ?1 AND assignee_id = ?2
                AND personal_owner_id IS NULL
                AND status IN ('open', 'transferred')
              ORDER BY id",
        )
        .map_err(StoreError::from)?;
    let rows = statement
        .query_map(params![org, actor_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(StoreError::from)?;
    let mut targets = Vec::new();
    for row in rows {
        targets.push(row.map_err(StoreError::from)?);
    }
    drop(statement);
    let mut unassigned = 0_u64;
    for (conversation_id, status) in targets {
        let changed = conn
            .execute(
                "UPDATE conversations
                    SET assignee_id = NULL, assigned_at = NULL,
                        version = version + 1, updated_at = ?3
                  WHERE org_id = ?1 AND id = ?2 AND assignee_id = ?4
                    AND personal_owner_id IS NULL
                    AND status IN ('open', 'transferred')",
                params![org, conversation_id, now, actor_id],
            )
            .map_err(StoreError::from)?;
        if changed == 0 {
            continue;
        }
        unassigned += 1;
        let audit_id = poph_types::AuditId::generate().to_string();
        let detail = serde_json::json!({
            "assignee_id": null,
            "previous_assignee_id": actor_id,
            "event_id": event_id,
        })
        .to_string();
        conn.execute(
            "INSERT INTO audit_log
                (id, org_id, actor_kind, actor_id, action, entity, entity_id, detail_json,
                 created_at)
             VALUES (?1, ?2, 'system', NULL, 'assign', 'conversation', ?3, ?4, ?5)",
            params![audit_id, org, conversation_id, detail, now],
        )
        .map_err(StoreError::from)?;
        let event_detail = serde_json::json!({
            "conversation_id": &conversation_id,
            "status": &status,
            "assignee_id": null,
            "assigned_at": null,
            "previous_assignee_id": actor_id,
            "actor_id": null,
        })
        .to_string();
        write_org_event(
            conn,
            org,
            Some(&conversation_id),
            EVENT_CONVERSATION_UPDATED,
            &event_detail,
            now,
        )?;
        write_org_event(
            conn,
            org,
            Some(&conversation_id),
            EVENT_ASSIGNMENT_CHANGED,
            &event_detail,
            now,
        )?;
    }
    Ok(unassigned)
}

pub(crate) fn require_active(
    conn: &Connection,
    org: &str,
    actor_id: &str,
) -> TransitionOutcome<()> {
    let inactive: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM actor_offboarding_state
              WHERE org_id = ?1 AND actor_id = ?2 AND inactive_at IS NOT NULL",
            params![org, actor_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    if inactive.is_some() {
        return Err(StoreError::Domain(DomainError::Conflict {
            entity: "actor",
            id: actor_id.to_owned(),
            reason: "the actor was offboarded and waits for a new authenticated session".to_owned(),
        }));
    }
    Ok(())
}

fn conflict(event_id: &str, reason: &str) -> StoreError {
    StoreError::Domain(DomainError::Conflict {
        entity: "actor offboarding",
        id: event_id.to_owned(),
        reason: reason.to_owned(),
    })
}
