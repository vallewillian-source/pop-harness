use poph_types::{ConversationId, OrgId, PushSubscriptionId};
use rusqlite::OptionalExtension;
use rusqlite::params;

use super::conversations::{member_line_sql, personal_visibility_sql};
use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::model::OrgEvent;
use crate::repos::column_id;
use crate::repos::org_events::event_row;

pub const LIMIT_PUSH_EVENTS: u32 = 200;

const COLUMNS: &str = "id, org_id, actor_id, endpoint, p256dh, auth, created_at";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushSubscription {
    pub id: PushSubscriptionId,
    pub org_id: OrgId,
    pub actor_id: String,
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPushSubscription {
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushTarget {
    pub subscription: PushSubscription,
    pub channel: String,
    pub department: Option<String>,
    pub assignee_id: Option<String>,
}

pub struct PushSubscriptions<'a>(pub(crate) &'a Store);

impl PushSubscriptions<'_> {
    pub fn register(
        &self,
        org: OrgId,
        actor: &str,
        fresh: NewPushSubscription,
    ) -> TransitionOutcome<PushSubscription> {
        self.register_person(org, actor, true, fresh)
    }

    pub fn register_person(
        &self,
        org: OrgId,
        actor: &str,
        person_eligible: bool,
        fresh: NewPushSubscription,
    ) -> TransitionOutcome<PushSubscription> {
        let now = self.0.now();
        let id = PushSubscriptionId::generate().to_string();
        let text_org = org.to_string();
        let actor = actor.to_owned();
        let person_eligible = i64::from(person_eligible);
        self.0.write(move |conn| {
            conn.query_row(
                &format!(
                    "INSERT INTO push_subscriptions
                        (id, org_id, actor_id, endpoint, p256dh, auth, created_at, person_eligible)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                     ON CONFLICT (org_id, endpoint) DO UPDATE SET
                        actor_id = excluded.actor_id,
                        p256dh = excluded.p256dh,
                        auth = excluded.auth,
                        person_eligible = excluded.person_eligible
                     RETURNING {COLUMNS}"
                ),
                params![
                    id,
                    text_org,
                    actor,
                    fresh.endpoint,
                    fresh.p256dh,
                    fresh.auth,
                    now,
                    person_eligible
                ],
                subscription_row,
            )
            .map_err(StoreError::from)
        })
    }

    pub fn remove(
        &self,
        org: OrgId,
        id: PushSubscriptionId,
        actor: &str,
    ) -> TransitionOutcome<bool> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let actor = actor.to_owned();
        self.0.write(move |conn| {
            conn.execute(
                "DELETE FROM push_subscriptions
                  WHERE org_id = ?1 AND id = ?2 AND actor_id = ?3",
                params![text_org, text_id, actor],
            )
            .map(|deleted| deleted > 0)
            .map_err(StoreError::from)
        })
    }

    pub fn remove_endpoint(&self, org: OrgId, endpoint: &str) -> TransitionOutcome<bool> {
        let text_org = org.to_string();
        let endpoint = endpoint.to_owned();
        self.0.write(move |conn| {
            conn.execute(
                "DELETE FROM push_subscriptions WHERE org_id = ?1 AND endpoint = ?2",
                params![text_org, endpoint],
            )
            .map(|deleted| deleted > 0)
            .map_err(StoreError::from)
        })
    }

    pub fn find_for_actor_by_endpoint(
        &self,
        org: OrgId,
        actor: &str,
        endpoint: &str,
    ) -> TransitionOutcome<Option<PushSubscription>> {
        let text_org = org.to_string();
        let actor = actor.to_owned();
        let endpoint = endpoint.to_owned();
        self.0.read(move |conn| {
            conn.query_row(
                &format!(
                    "SELECT {COLUMNS} FROM push_subscriptions
                      WHERE org_id = ?1 AND actor_id = ?2 AND endpoint = ?3"
                ),
                params![text_org, actor, endpoint],
                subscription_row,
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    pub fn remove_for_actor_by_endpoint(
        &self,
        org: OrgId,
        actor: &str,
        endpoint: &str,
    ) -> TransitionOutcome<bool> {
        let text_org = org.to_string();
        let actor = actor.to_owned();
        let endpoint = endpoint.to_owned();
        self.0.write(move |conn| {
            conn.execute(
                "DELETE FROM push_subscriptions
                  WHERE org_id = ?1 AND actor_id = ?2 AND endpoint = ?3",
                params![text_org, actor, endpoint],
            )
            .map(|deleted| deleted > 0)
            .map_err(StoreError::from)
        })
    }

    pub fn target_for_actor(
        &self,
        org: OrgId,
        conversation: ConversationId,
        actor: &str,
        person: Option<&str>,
    ) -> TransitionOutcome<Option<PushTarget>> {
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        let actor = actor.to_owned();
        let query_actor = actor.clone();
        let query_person = person.map(str::to_owned);
        let found = self.0.read(move |conn| {
            let member = member_line_sql("c", "?3");
            let role = format!(
                "c.assignee_id = ?3
                 OR {owned}
                 OR (NOT {hidden}
                     AND (c.target_department_id IN (
                              SELECT department_id FROM department_memberships
                               WHERE org_id = ?1 AND actor_id = ?3)
                          OR (c.channel = 'internal' AND EXISTS (
                              SELECT 1 FROM conversation_participants p
                               WHERE p.conversation_id = c.id
                                 AND p.actor_id = ?3))))",
                owned = member.owned_by_actor,
                hidden = member.owned_by_other,
            );
            let visible = personal_visibility_sql("c", "?4", &role);
            conn.query_row(
                &format!(
                    "SELECT c.channel, c.assignee_id, d.name
                       FROM conversations c
                       LEFT JOIN departments d
                         ON d.org_id = c.org_id AND d.id = c.target_department_id
                      WHERE c.org_id = ?1 AND c.id = ?2
                        AND (c.status <> 'closed' OR c.channel = 'internal')
                        AND ({visible})
                      LIMIT 1"
                ),
                params![text_org, text_conversation, query_actor, query_person],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, Option<String>>(2)?,
                    ))
                },
            )
            .optional()
            .map_err(StoreError::from)
        })?;
        Ok(found.map(|(channel, assignee_id, department)| PushTarget {
            subscription: PushSubscription {
                id: PushSubscriptionId::generate(),
                org_id: org,
                actor_id: actor,
                endpoint: String::new(),
                p256dh: String::new(),
                auth: String::new(),
                created_at: 0,
            },
            channel,
            department,
            assignee_id,
        }))
    }

    pub fn event_by_seq(&self, org: OrgId, seq: u64) -> TransitionOutcome<Option<OrgEvent>> {
        let Ok(seq) = i64::try_from(seq) else {
            return Ok(None);
        };
        let text_org = org.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                "SELECT seq, org_id, conversation_id, kind, payload, created_at
                   FROM org_events
                  WHERE org_id = ?1 AND seq = ?2",
                params![text_org, seq],
                event_row,
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    pub fn targets(
        &self,
        org: OrgId,
        conversation: ConversationId,
    ) -> TransitionOutcome<Vec<PushTarget>> {
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        self.0.read(move |conn| {
            let member = member_line_sql("c", "s.actor_id");
            let role = format!(
                "c.assignee_id = s.actor_id
                 OR {owned}
                 OR (NOT {hidden}
                     AND (c.target_department_id IN (
                              SELECT department_id FROM department_memberships
                               WHERE org_id = ?1 AND actor_id = s.actor_id)
                          OR (c.channel = 'internal' AND EXISTS (
                              SELECT 1 FROM conversation_participants p
                               WHERE p.conversation_id = c.id
                                 AND p.actor_id = s.actor_id))))",
                owned = member.owned_by_actor,
                hidden = member.owned_by_other,
            );
            let visible = personal_visibility_sql(
                "c",
                "CASE WHEN s.person_eligible = 1 THEN s.actor_id ELSE NULL END",
                &role,
            );
            let mut statement = conn.prepare(&format!(
                "SELECT s.id, s.org_id, s.actor_id, s.endpoint, s.p256dh, s.auth, s.created_at,
                        c.channel, c.assignee_id, d.name
                   FROM push_subscriptions s
                   JOIN conversations c ON c.org_id = s.org_id AND c.id = ?2
                   LEFT JOIN departments d
                     ON d.org_id = c.org_id AND d.id = c.target_department_id
                  WHERE s.org_id = ?1
                    AND (c.status <> 'closed' OR c.channel = 'internal')
                    AND ({visible})
                  ORDER BY s.actor_id, s.id"
            ))?;
            let rows = statement.query_map(params![text_org, text_conversation], |row| {
                Ok(PushTarget {
                    subscription: PushSubscription {
                        id: column_id(row, 0)?,
                        org_id: column_id(row, 1)?,
                        actor_id: row.get(2)?,
                        endpoint: row.get(3)?,
                        p256dh: row.get(4)?,
                        auth: row.get(5)?,
                        created_at: row.get(6)?,
                    },
                    channel: row.get(7)?,
                    assignee_id: row.get(8)?,
                    department: row.get(9)?,
                })
            })?;
            let mut targets = Vec::new();
            for row in rows {
                targets.push(row?);
            }
            Ok(targets)
        })
    }

    pub fn latest_event_seq(&self) -> TransitionOutcome<u64> {
        self.0.read(|conn| {
            let seq: i64 =
                conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM org_events", [], |row| {
                    row.get(0)
                })?;
            Ok(u64::try_from(seq).unwrap_or(0))
        })
    }

    pub fn pending_events(&self, after: u64, limit: u32) -> TransitionOutcome<Vec<OrgEvent>> {
        let after = after.min(i64::MAX as u64) as i64;
        let limit = i64::from(limit.clamp(1, LIMIT_PUSH_EVENTS));
        self.0.read(move |conn| {
            let mut statement = conn.prepare(
                "SELECT seq, org_id, conversation_id, kind, payload, created_at
                   FROM org_events
                  WHERE seq > ?1
                  ORDER BY seq LIMIT ?2",
            )?;
            let rows = statement.query_map(params![after, limit], event_row)?;
            let mut events = Vec::new();
            for row in rows {
                events.push(row?);
            }
            Ok(events)
        })
    }
}

fn subscription_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<PushSubscription> {
    Ok(PushSubscription {
        id: column_id(row, 0)?,
        org_id: column_id(row, 1)?,
        actor_id: row.get(2)?,
        endpoint: row.get(3)?,
        p256dh: row.get(4)?,
        auth: row.get(5)?,
        created_at: row.get(6)?,
    })
}
