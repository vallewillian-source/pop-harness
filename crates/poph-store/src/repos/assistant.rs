use poph_types::{AgentId, AssistantThreadId, ConversationId, OrgId, TurnId};
use rusqlite::{OptionalExtension, Row, named_params, params};

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::model::{Agent, AssistantThread, AssistantThreadStatus, NewAgent};
use crate::repos::{column_id, column_u64};

const COLUMNS: &str = "id, org_id, user_sub, title, status, conversation_id, created_at,
    updated_at, version";

pub struct Assistant<'a>(pub(crate) &'a Store);

impl Assistant<'_> {
    pub fn create(
        &self,
        org: OrgId,
        user_sub: &str,
        title: &str,
        conversation: ConversationId,
    ) -> TransitionOutcome<AssistantThread> {
        let id = AssistantThreadId::generate();
        let now = self.0.now();
        let text_id = id.to_string();
        let text_org = org.to_string();
        let text_user = user_sub.to_owned();
        let text_title = title.to_owned();
        let text_conversation = conversation.to_string();
        self.0.write(move |conn| {
            conn.execute(
                "INSERT INTO assistant_threads
                    (id, org_id, user_sub, title, status, conversation_id, created_at,
                     updated_at, version)
                 VALUES (?1, ?2, ?3, ?4, 'open', ?5, ?6, ?6, 1)",
                params![
                    text_id,
                    text_org,
                    text_user,
                    text_title,
                    text_conversation,
                    now
                ],
            )
            .map_err(StoreError::from)
        })?;
        self.get(org, user_sub, id)
    }

    pub fn get(
        &self,
        org: OrgId,
        user_sub: &str,
        id: AssistantThreadId,
    ) -> TransitionOutcome<AssistantThread> {
        let text_org = org.to_string();
        let text_user = user_sub.to_owned();
        let text_id = id.to_string();
        let located = self.0.read(move |conn| {
            conn.query_row(
                &format!(
                    "SELECT {COLUMNS} FROM assistant_threads
                      WHERE org_id = ?1 AND user_sub = ?2 AND id = ?3"
                ),
                params![text_org, text_user, text_id],
                row,
            )
            .optional()
            .map_err(StoreError::from)
        })?;
        super::require(located, "assistant thread", &id.to_string())
    }

    pub fn by_conversation(
        &self,
        org: OrgId,
        conversation: ConversationId,
    ) -> TransitionOutcome<Option<AssistantThread>> {
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                &format!(
                    "SELECT {COLUMNS} FROM assistant_threads
                      WHERE org_id = ?1 AND conversation_id = ?2"
                ),
                params![text_org, text_conversation],
                row,
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    pub fn list(
        &self,
        org: OrgId,
        user_sub: &str,
        after: Option<AssistantThreadId>,
        limit: u32,
    ) -> TransitionOutcome<Vec<AssistantThread>> {
        let text_org = org.to_string();
        let text_user = user_sub.to_owned();
        let after = after.map(|id| id.to_string());
        let limit = i64::from(limit.clamp(1, 200));
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS} FROM assistant_threads
                  WHERE org_id = ?1 AND user_sub = ?2
                    AND (?3 IS NULL OR id < ?3)
                  ORDER BY id DESC LIMIT ?4"
            ))?;
            let rows = statement.query_map(params![text_org, text_user, after, limit], row)?;
            let mut threads = Vec::new();
            for row in rows {
                threads.push(row?);
            }
            Ok(threads)
        })
    }

    pub fn update(
        &self,
        org: OrgId,
        user_sub: &str,
        id: AssistantThreadId,
        expected: u64,
        title: Option<String>,
        status: Option<AssistantThreadStatus>,
    ) -> TransitionOutcome<AssistantThread> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_user = user_sub.to_owned();
        let text_id = id.to_string();
        let status = status.map(AssistantThreadStatus::as_text);
        let expected_i64 = expected as i64;
        let effect = self.0.write(move |conn| {
            conn.execute(
                "UPDATE assistant_threads SET
                    title = COALESCE(:title, title),
                    status = COALESCE(:status, status),
                    version = version + 1,
                    updated_at = :now
                  WHERE id = :id AND org_id = :org AND user_sub = :user
                    AND version = :expected",
                named_params! {
                    ":title": title,
                    ":status": status,
                    ":now": now,
                    ":id": text_id,
                    ":org": text_org,
                    ":user": text_user,
                    ":expected": expected_i64,
                },
            )
            .map_err(StoreError::from)
        })?;
        if effect == 0 {
            return Err(self.conflict(org, user_sub, id, expected));
        }
        self.get(org, user_sub, id)
    }

    pub fn delete(
        &self,
        org: OrgId,
        user_sub: &str,
        id: AssistantThreadId,
    ) -> TransitionOutcome<()> {
        let text_org = org.to_string();
        let text_user = user_sub.to_owned();
        let text_id = id.to_string();
        let found = self.0.write(move |conn| {
            let conversation: Option<String> = conn
                .query_row(
                    "SELECT conversation_id FROM assistant_threads
                      WHERE org_id = ?1 AND user_sub = ?2 AND id = ?3",
                    params![text_org, text_user, text_id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            let Some(conversation) = conversation else {
                return Ok(false);
            };
            conn.execute(
                "DELETE FROM conversations WHERE org_id = ?1 AND id = ?2",
                params![text_org, conversation],
            )
            .map_err(StoreError::from)?;
            conn.execute(
                "DELETE FROM assistant_threads WHERE org_id = ?1 AND user_sub = ?2 AND id = ?3",
                params![text_org, text_user, text_id],
            )
            .map_err(StoreError::from)?;
            Ok(true)
        })?;
        if found {
            Ok(())
        } else {
            Err(StoreError::Domain(poph_types::DomainError::NotFound {
                entity: "assistant thread",
                id: id.to_string(),
            }))
        }
    }

    pub fn ensure_agent(
        &self,
        org: OrgId,
        provider: &str,
        model: &str,
        prompt: &str,
    ) -> TransitionOutcome<Agent> {
        let agent = match self.0.agents().assistant(org)? {
            Some(agent) => agent,
            None => match self.0.agents().create(
                org,
                NewAgent {
                    name: "assistant".to_owned(),
                    slug: "assistant".to_owned(),
                    description: "Console assistant".to_owned(),
                    kind: "assistant".to_owned(),
                    provider: provider.to_owned(),
                    model: model.to_owned(),
                    grouping_window_ms: 1,
                    ..NewAgent::default()
                },
            ) {
                Ok(agent) => agent,
                Err(error) => match self.0.agents().assistant(org)? {
                    Some(agent) => agent,
                    None => return Err(error),
                },
            },
        };
        self.store_prompt(org, agent.id, prompt)?;
        Ok(agent)
    }

    fn store_prompt(&self, org: OrgId, agent: AgentId, prompt: &str) -> TransitionOutcome<()> {
        match self.0.instructions().get(org, agent) {
            Ok(existing) if existing.markdown == prompt => Ok(()),
            Ok(existing) => self
                .0
                .instructions()
                .save(org, agent, existing.version, "{}", prompt, false)
                .map(|_| ()),
            Err(error) if error.is_not_found() => self
                .0
                .instructions()
                .save(org, agent, 0, "{}", prompt, false)
                .map(|_| ()),
            Err(error) => Err(error),
        }
    }

    pub fn mark_turn_bucket(
        &self,
        org: OrgId,
        turn: TurnId,
        bucket: &str,
    ) -> TransitionOutcome<()> {
        let text_org = org.to_string();
        let text_turn = turn.to_string();
        let bucket = bucket.to_owned();
        self.0.write(move |conn| {
            conn.execute(
                "UPDATE turns SET bucket = ?3 WHERE org_id = ?1 AND id = ?2",
                params![text_org, text_turn, bucket],
            )
            .map_err(StoreError::from)
            .map(|_| ())
        })
    }

    pub fn turn_bucket(&self, org: OrgId, turn: TurnId) -> TransitionOutcome<Option<String>> {
        let text_org = org.to_string();
        let text_turn = turn.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                "SELECT bucket FROM turns WHERE org_id = ?1 AND id = ?2",
                params![text_org, text_turn],
                |row| row.get(0),
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    fn conflict(
        &self,
        org: OrgId,
        user_sub: &str,
        id: AssistantThreadId,
        expected: u64,
    ) -> StoreError {
        let text_org = org.to_string();
        let text_user = user_sub.to_owned();
        let text_id = id.to_string();
        self.0
            .read(move |conn| {
                let owned: Option<i64> = conn
                    .query_row(
                        "SELECT version FROM assistant_threads
                          WHERE org_id = ?1 AND user_sub = ?2 AND id = ?3",
                        params![text_org, text_user, text_id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(StoreError::from)?;
                Ok(match owned {
                    Some(current) if current.max(0) as u64 == expected => StoreError::Internal(
                        "assistant thread update reported no effect".to_owned(),
                    ),
                    Some(current) => StoreError::Domain(poph_types::DomainError::VersionConflict {
                        entity: "assistant thread",
                        id: id.to_string(),
                        expected,
                        current: current.max(0) as u64,
                    }),
                    None => StoreError::Domain(poph_types::DomainError::NotFound {
                        entity: "assistant thread",
                        id: id.to_string(),
                    }),
                })
            })
            .unwrap_or_else(|error| error)
    }
}

fn row(row: &Row<'_>) -> rusqlite::Result<AssistantThread> {
    let status: String = row.get(4)?;
    Ok(AssistantThread {
        id: column_id(row, 0)?,
        org_id: column_id(row, 1)?,
        user_sub: row.get(2)?,
        title: row.get(3)?,
        status: AssistantThreadStatus::from_text(&status).map_err(|_| {
            rusqlite::Error::FromSqlConversionFailure(
                4,
                rusqlite::types::Type::Text,
                Box::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "unknown assistant thread status",
                )),
            )
        })?,
        conversation_id: column_id(row, 5)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
        version: column_u64(row, 8)?,
    })
}
