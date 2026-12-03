use poph_types::{EffectId, EffectState, OrgId};
use rusqlite::{OptionalExtension, params};

use super::executions::{COLUMNS_EFFECT, effect_row};
use crate::Store;
use crate::error::{TransitionOutcome, StoreError};
use crate::model::FlowEffect;

pub struct Effects<'a>(pub(crate) &'a Store);

impl Effects<'_> {
    pub fn orgs_with_pending(&self) -> TransitionOutcome<Vec<OrgId>> {
        let now = self.0.now();
        self.0.read(move |conn| {
            let mut statement = conn
                .prepare(
                    "SELECT DISTINCT org_id FROM flow_effects
                      WHERE state IN ('pending', 'sending')
                        AND (next_attempt_at IS NULL OR next_attempt_at <= ?1)
                      ORDER BY org_id",
                )
                .map_err(StoreError::from)?;
            let rows = statement
                .query_map(params![now], |row| row.get::<_, String>(0))
                .map_err(StoreError::from)?;
            let mut orgs = Vec::new();
            for row in rows {
                let text = row.map_err(StoreError::from)?;
                orgs.push(text.parse().map_err(StoreError::Domain)?);
            }
            Ok(orgs)
        })
    }

    pub fn list_pending(&self, org: OrgId, limit: u32) -> TransitionOutcome<Vec<FlowEffect>> {
        let now = self.0.now();
        let text_org = org.to_string();
        let limit = i64::from(limit.clamp(1, 1000));
        self.0.read(move |conn| {
            let mut statement = conn
                .prepare(&format!(
                    "SELECT {COLUMNS_EFFECT} FROM flow_effects
                      WHERE org_id = ?1 AND state IN ('pending', 'sending')
                        AND (next_attempt_at IS NULL OR next_attempt_at <= ?2)
                      ORDER BY created_at, id LIMIT ?3"
                ))
                .map_err(StoreError::from)?;
            let rows = statement
                .query_map(params![text_org, now, limit], effect_row)
                .map_err(StoreError::from)?;
            let mut effects = Vec::new();
            for row in rows {
                effects.push(row.map_err(StoreError::from)?);
            }
            Ok(effects)
        })
    }

    pub fn get(&self, org: OrgId, id: EffectId) -> TransitionOutcome<FlowEffect> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let located = self.0.read(move |conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS_EFFECT} FROM flow_effects WHERE org_id = ?1 AND id = ?2"),
                params![text_org, text_id],
                effect_row,
            )
            .optional()
            .map_err(StoreError::from)
        })?;
        super::require(located, "effect", &id.to_string())
    }

    pub fn start_send(&self, org: OrgId, id: EffectId) -> TransitionOutcome<u32> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        self.0.write(move |conn| {
            let attempts = conn
                .query_row(
                    "UPDATE flow_effects
                        SET state = 'sending', attempts = attempts + 1, last_error = NULL
                      WHERE org_id = ?1 AND id = ?2 AND state IN ('pending', 'sending')
                      RETURNING attempts",
                    params![text_org, text_id],
                    |row| row.get::<_, i64>(0),
                )
                .optional()
                .map_err(StoreError::from)?
                .ok_or_else(|| {
                    StoreError::Internal(format!("effect `{text_id}` was not waiting for delivery"))
                })?;
            Ok(attempts.max(0) as u32)
        })
    }

    pub fn confirm_send(&self, org: OrgId, id: EffectId) -> TransitionOutcome<()> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_id = id.to_string();
        self.0.write(move |conn| {
            conn.execute(
                "UPDATE flow_effects
                    SET state = 'sent', sent_at = ?3, next_attempt_at = NULL
                  WHERE org_id = ?1 AND id = ?2",
                params![text_org, text_id, now],
            )
            .map(|_| ())
            .map_err(StoreError::from)
        })
    }

    pub fn fail_send(
        &self,
        org: OrgId,
        id: EffectId,
        reason: &str,
        definitivo: bool,
        next_attempt: Option<i64>,
    ) -> TransitionOutcome<()> {
        let state = if definitivo {
            EffectState::Failed
        } else {
            EffectState::Pending
        };
        let next = if definitivo { None } else { next_attempt };
        let text_org = org.to_string();
        let text_id = id.to_string();
        let reason = reason.to_owned();
        self.0.write(move |conn| {
            conn.execute(
                "UPDATE flow_effects
                    SET state = ?3, last_error = ?4, next_attempt_at = ?5, sent_at = NULL
                  WHERE org_id = ?1 AND id = ?2",
                params![text_org, text_id, state.as_text(), reason, next],
            )
            .map(|_| ())
            .map_err(StoreError::from)
        })
    }

    pub fn adiar(&self, org: OrgId, id: EffectId, next_attempt: i64) -> TransitionOutcome<()> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        self.0.write(move |conn| {
            conn.execute(
                "UPDATE flow_effects
                    SET next_attempt_at = ?3
                  WHERE org_id = ?1 AND id = ?2 AND state = 'pending'",
                params![text_org, text_id, next_attempt],
            )
            .map(|_| ())
            .map_err(StoreError::from)
        })
    }
}
