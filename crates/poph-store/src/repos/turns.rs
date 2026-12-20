use std::collections::HashMap;

use poph_types::{AgentId, AuditId, ConversationId, MessageId, OrgId, TurnId};
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::model::{
    AuditEntry, ConversationTurnProof, NewAuditEntry, Page, Turn, TurnFinalization, TurnState,
};
use crate::repos::org_events::{EVENT_TURN_FINISHED, EVENT_TURN_STARTED, write as write_event};
use crate::repos::{belongs, column_id, id_optional};

const COLUMNS_TURN: &str = "id, org_id, conversation_id, agent_id, state, jev_json,
    retrieved_json, tools_json, timings_json, input_tokens, output_tokens, cost_micros, error,
    started_at, finished_at";

const COLUMNS_AUDIT: &str =
    "id, org_id, actor_kind, actor_id, action, entity, entity_id, detail_json, via, created_at";

pub struct Turns<'a>(pub(crate) &'a Store);

impl Turns<'_> {
    pub fn start(
        &self,
        org: OrgId,
        conversation: ConversationId,
        agent: Option<AgentId>,
    ) -> TransitionOutcome<Turn> {
        self.start_with_messages(org, conversation, agent, &[])
    }

    pub fn start_with_messages(
        &self,
        org: OrgId,
        conversation: ConversationId,
        agent: Option<AgentId>,
        messages: &[MessageId],
    ) -> TransitionOutcome<Turn> {
        let id = TurnId::generate();
        let now = self.0.now();
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        let text_id = id.to_string();
        let messages_json = serde_json::to_string(messages).map_err(|error| {
            StoreError::Domain(poph_types::DomainError::Validation {
                field: "messages_json",
                reason: error.to_string(),
            })
        })?;
        self.0.write(move |conn| {
            if let Some(agent) = agent {
                belongs(conn, "agents", "agent", &text_org, &agent.to_string())?;
            }
            conn.execute(
                "INSERT INTO turns
                    (id, org_id, conversation_id, agent_id, state, jev_json, retrieved_json,
                     tools_json, timings_json, messages_json, input_tokens, output_tokens,
                     cost_micros, error, started_at, finished_at)
                 VALUES (?1, ?2, ?3, ?4, 'running', '{}', '[]', '[]', '{}', ?5, 0, 0, 0, NULL, ?6, NULL)",
                params![
                    text_id,
                    text_org,
                    text_conversation,
                    agent.map(|agent| agent.to_string()),
                    messages_json,
                    now
                ],
            )
            .map_err(StoreError::from)?;
            publish_turn(
                conn,
                &text_org,
                &text_conversation,
                &text_id,
                EVENT_TURN_STARTED,
                "running",
                now,
            )?;
            Ok(())
        })?;
        self.get(org, id)
    }

    pub fn answered(&self, org: OrgId, id: TurnId) -> TransitionOutcome<Vec<MessageId>> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let stored = self.0.read(move |conn| {
            conn.query_row(
                "SELECT messages_json FROM turns WHERE org_id = ?1 AND id = ?2",
                params![text_org, text_id],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(StoreError::from)
        })?;
        Ok(stored
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default())
    }

    pub fn finalise(
        &self,
        org: OrgId,
        id: TurnId,
        end: TurnFinalization,
    ) -> TransitionOutcome<Turn> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_id = id.to_string();
        let state = end.state.map(TurnState::as_text);
        self.0.write(move |conn| {
            let effect = conn
                .execute(
                    "UPDATE turns
                        SET state = COALESCE(?3, state),
                            jev_json = COALESCE(?4, jev_json),
                            retrieved_json = COALESCE(?5, retrieved_json),
                            tools_json = COALESCE(?6, tools_json),
                            timings_json = COALESCE(?7, timings_json),
                            input_tokens = COALESCE(?8, input_tokens),
                            output_tokens = COALESCE(?9, output_tokens),
                            cost_micros = COALESCE(?10, cost_micros),
                            error = ?11,
                            finished_at = ?12
                      WHERE org_id = ?1 AND id = ?2",
                    params![
                        text_org,
                        text_id,
                        state,
                        end.jev_json,
                        end.passages_json,
                        end.tools_json,
                        end.times_json,
                        end.input_tokens.map(i64::from),
                        end.output_tokens.map(i64::from),
                        end.cost_micros,
                        end.error,
                        now
                    ],
                )
                .map_err(StoreError::from)?;
            if effect == 0 {
                return Err(StoreError::Domain(poph_types::DomainError::NotFound {
                    entity: "turn",
                    id: id.to_string(),
                }));
            }
            let (conversation, final_state): (String, String) = conn
                .query_row(
                    "SELECT conversation_id, state FROM turns WHERE org_id = ?1 AND id = ?2",
                    params![text_org, text_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .map_err(StoreError::from)?;
            publish_turn(
                conn,
                &text_org,
                &conversation,
                &text_id,
                EVENT_TURN_FINISHED,
                &final_state,
                now,
            )
        })?;
        self.get(org, id)
    }

    pub fn fail_orphans(&self, org: OrgId, reason: &str, before: i64) -> TransitionOutcome<u64> {
        let now = self.0.now();
        let text_org = org.to_string();
        let reason = reason.to_owned();
        let effect = self.0.write(move |conn| {
            let orphans = {
                let mut statement = conn.prepare(
                    "SELECT id, conversation_id FROM turns
                      WHERE org_id = ?1 AND state = 'running' AND started_at <= ?2
                      ORDER BY id",
                )?;
                let rows = statement.query_map(params![text_org, before], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?;
                let mut collected = Vec::new();
                for row in rows {
                    collected.push(row?);
                }
                collected
            };
            let effect = conn
                .execute(
                    "UPDATE turns
                        SET state = 'failed', error = ?3, finished_at = ?4
                      WHERE org_id = ?1 AND state = 'running' AND started_at <= ?2",
                    params![text_org, before, reason, now],
                )
                .map_err(StoreError::from)?;
            for (turn, conversation) in &orphans {
                publish_turn(
                    conn,
                    &text_org,
                    conversation,
                    turn,
                    EVENT_TURN_FINISHED,
                    "failed",
                    now,
                )?;
            }
            Ok(u64::try_from(effect).unwrap_or(u64::MAX))
        })?;
        Ok(effect)
    }

    pub fn get(&self, org: OrgId, id: TurnId) -> TransitionOutcome<Turn> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let located = self.0.read(move |conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS_TURN} FROM turns WHERE org_id = ?1 AND id = ?2"),
                params![text_org, text_id],
                turn_row,
            )
            .optional()
            .map_err(StoreError::from)
        })?;
        super::require(located, "turn", &id.to_string())
    }

    pub fn in_progress(&self, org: OrgId, conversation: ConversationId) -> TransitionOutcome<bool> {
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                "SELECT 1 FROM turns
                  WHERE org_id = ?1 AND conversation_id = ?2 AND state = 'running'
                  LIMIT 1",
                params![text_org, text_conversation],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map(|finding| finding.is_some())
            .map_err(StoreError::from)
        })
    }

    pub fn latest(
        &self,
        org: OrgId,
        conversation: ConversationId,
    ) -> TransitionOutcome<Option<Turn>> {
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                &format!(
                    "SELECT {COLUMNS_TURN} FROM turns
                      WHERE org_id = ?1 AND conversation_id = ?2
                      ORDER BY id DESC LIMIT 1"
                ),
                params![text_org, text_conversation],
                turn_row,
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    pub fn proofs(
        &self,
        org: OrgId,
        conversations: &[ConversationId],
    ) -> TransitionOutcome<HashMap<ConversationId, ConversationTurnProof>> {
        let mut proofs = HashMap::new();
        if conversations.is_empty() {
            return Ok(proofs);
        }
        let text_org = org.to_string();
        let placeholders = conversations
            .iter()
            .enumerate()
            .map(|(index, _)| format!("?{}", index + 2))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "SELECT t.conversation_id,
                    COALESCE(SUM(CASE WHEN t.state = 'done' AND t.error IS NULL THEN 1 ELSE 0 END), 0),
                    (SELECT t2.state FROM turns t2
                      WHERE t2.org_id = t.org_id AND t2.conversation_id = t.conversation_id
                      ORDER BY t2.id DESC LIMIT 1)
               FROM turns t
              WHERE t.org_id = ?1 AND t.conversation_id IN ({placeholders})
              GROUP BY t.conversation_id"
        );
        self.0.read(move |conn| {
            let mut parameters: Vec<rusqlite::types::Value> =
                vec![rusqlite::types::Value::Text(text_org)];
            parameters.extend(
                conversations
                    .iter()
                    .map(|id| rusqlite::types::Value::Text(id.to_string())),
            );
            let mut statement = conn.prepare(&sql)?;
            let rows =
                statement.query_map(rusqlite::params_from_iter(parameters.iter()), |row| {
                    let proof = ConversationTurnProof {
                        conversation_id: column_id(row, 0)?,
                        answered_turns: u64::try_from(row.get::<_, i64>(1)?.max(0)).unwrap_or(0),
                        last_turn_state: row
                            .get::<_, Option<String>>(2)?
                            .map(|state| {
                                TurnState::from_text(&state).map_err(|error| {
                                    rusqlite::Error::FromSqlConversionFailure(
                                        2,
                                        rusqlite::types::Type::Text,
                                        Box::new(error),
                                    )
                                })
                            })
                            .transpose()?,
                    };
                    Ok(proof)
                })?;
            for row in rows {
                let proof = row?;
                proofs.insert(proof.conversation_id, proof);
            }
            Ok(proofs)
        })
    }

    pub fn list(
        &self,
        org: OrgId,
        conversation: ConversationId,
        page: Page,
    ) -> TransitionOutcome<Vec<Turn>> {
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        let after = page.after.map(|id| id.to_string());
        let limit = i64::from(page.limit);
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS_TURN} FROM turns
                  WHERE org_id = ?1 AND conversation_id = ?2 AND (?3 IS NULL OR id > ?3)
                  ORDER BY id LIMIT ?4"
            ))?;
            let rows = statement
                .query_map(params![text_org, text_conversation, after, limit], turn_row)?;
            let mut turns = Vec::new();
            for row in rows {
                turns.push(row?);
            }
            Ok(turns)
        })
    }
}

pub struct Audit<'a>(pub(crate) &'a Store);

impl Audit<'_> {
    pub fn list_globals(&self, page: Page) -> TransitionOutcome<Vec<AuditEntry>> {
        let after = page.after.map(|id| id.to_string());
        let limit = i64::from(page.limit);
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS_AUDIT} FROM audit_log WHERE org_id IS NULL AND (?1 IS NULL OR id < ?1) ORDER BY id DESC LIMIT ?2"
            ))?;
            let rows = statement.query_map(params![after, limit], audit_row)?;
            let mut records = Vec::new();
            for row in rows { records.push(row?); }
            Ok(records)
        })
    }

    pub fn register(
        &self,
        org: Option<OrgId>,
        new: NewAuditEntry,
    ) -> TransitionOutcome<AuditEntry> {
        self.register_via(org, new, None)
    }

    pub fn register_via(
        &self,
        org: Option<OrgId>,
        new: NewAuditEntry,
        via: Option<String>,
    ) -> TransitionOutcome<AuditEntry> {
        let registration = AuditEntry {
            id: AuditId::generate(),
            org_id: org,
            actor_kind: new.actor_kind,
            actor_id: new.actor_id,
            action: new.action,
            entity: new.entity,
            entity_id: new.entity_id,
            detail_json: new.detail_json,
            via,
            created_at: self.0.now(),
        };
        let for_write = registration.clone();
        self.0.write(move |conn| {
            conn.execute(
                "INSERT INTO audit_log
                    (id, org_id, actor_kind, actor_id, action, entity, entity_id, detail_json, via,
                     created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    for_write.id.to_string(),
                    for_write.org_id.map(|org| org.to_string()),
                    for_write.actor_kind,
                    for_write.actor_id,
                    for_write.action,
                    for_write.entity,
                    for_write.entity_id,
                    for_write.detail_json,
                    for_write.via,
                    for_write.created_at
                ],
            )
            .map_err(StoreError::from)?;
            Ok(())
        })?;
        Ok(registration)
    }

    pub fn list(&self, org: OrgId, page: Page) -> TransitionOutcome<Vec<AuditEntry>> {
        let text_org = org.to_string();
        let after = page.after.map(|id| id.to_string());
        let limit = i64::from(page.limit);
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS_AUDIT} FROM audit_log
                  WHERE org_id = ?1 AND (?2 IS NULL OR id < ?2)
                  ORDER BY id DESC LIMIT ?3"
            ))?;
            let rows = statement.query_map(params![text_org, after, limit], audit_row)?;
            let mut records = Vec::new();
            for row in rows {
                records.push(row?);
            }
            Ok(records)
        })
    }

    pub fn list_via(
        &self,
        org: OrgId,
        via: &str,
        page: Page,
    ) -> TransitionOutcome<Vec<AuditEntry>> {
        let text_org = org.to_string();
        let via = via.to_owned();
        let after = page.after.map(|id| id.to_string());
        let limit = i64::from(page.limit);
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS_AUDIT} FROM audit_log
                  WHERE org_id = ?1 AND via = ?2 AND (?3 IS NULL OR id < ?3)
                  ORDER BY id DESC LIMIT ?4"
            ))?;
            let rows = statement.query_map(params![text_org, via, after, limit], audit_row)?;
            let mut records = Vec::new();
            for row in rows {
                records.push(row?);
            }
            Ok(records)
        })
    }
}

fn publish_turn(
    conn: &rusqlite::Connection,
    org: &str,
    conversation: &str,
    turn: &str,
    kind: &str,
    state: &str,
    now: i64,
) -> TransitionOutcome<()> {
    let payload = serde_json::json!({
        "conversation_id": conversation,
        "turn_id": turn,
        "state": state,
    });
    write_event(
        conn,
        org,
        Some(conversation),
        kind,
        &payload.to_string(),
        now,
    )
    .map(|_| ())
}

fn turn_row(row: &Row<'_>) -> rusqlite::Result<Turn> {
    Ok(Turn {
        id: column_id(row, 0)?,
        org_id: column_id(row, 1)?,
        conversation_id: column_id(row, 2)?,
        agent_id: id_optional(row, 3)?,
        state: TurnState::from_text(&row.get::<_, String>(4)?).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                4,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?,
        jev_json: row.get(5)?,
        passages_json: row.get(6)?,
        tools_json: row.get(7)?,
        times_json: row.get(8)?,
        input_tokens: row.get(9)?,
        output_tokens: row.get(10)?,
        cost_micros: row.get(11)?,
        error: row.get(12)?,
        started_at: row.get(13)?,
        finished_at: row.get(14)?,
    })
}

fn audit_row(row: &Row<'_>) -> rusqlite::Result<AuditEntry> {
    Ok(AuditEntry {
        id: column_id(row, 0)?,
        org_id: id_optional(row, 1)?,
        actor_kind: row.get(2)?,
        actor_id: row.get(3)?,
        action: row.get(4)?,
        entity: row.get(5)?,
        entity_id: row.get(6)?,
        detail_json: row.get(7)?,
        via: row.get(8)?,
        created_at: row.get(9)?,
    })
}
