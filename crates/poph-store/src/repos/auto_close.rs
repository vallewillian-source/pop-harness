use poph_types::{ConversationId, OrgId};
use rusqlite::OptionalExtension;
use rusqlite::types::Value;

use crate::Store;
use crate::error::TransitionOutcome;
use crate::repos::conversations::{CloseSource, close_conversation_conn};

pub const REASON_CLOSING_INACTIVITY: &str = "closed automatically after customer inactivity";

const EXCLUDED_CHANNELS: [&str; 4] = ["internal", "assistant", "test", "site"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoCloseCandidate {
    pub id: ConversationId,
    pub version: u64,
    pub last_customer_at: i64,
}

pub struct AutoClose<'a>(pub(crate) &'a Store);

fn effective_channels(channels: &[String]) -> Vec<String> {
    channels
        .iter()
        .filter(|channel| !EXCLUDED_CHANNELS.contains(&channel.as_str()))
        .cloned()
        .collect()
}

fn candidates_query(
    org: &OrgId,
    cutoff: i64,
    channels: &[String],
    only: Option<ConversationId>,
    limit: i64,
) -> Option<(String, Vec<Value>)> {
    let effective = effective_channels(channels);
    if effective.is_empty() {
        return None;
    }
    let mut values: Vec<Value> = vec![Value::Text(org.to_string()), Value::Integer(cutoff)];
    let mut channel_marks = Vec::with_capacity(effective.len());
    for channel in &effective {
        values.push(Value::Text(channel.clone()));
        channel_marks.push(format!("?{}", values.len()));
    }
    let mut id_condition = String::new();
    if let Some(id) = only {
        values.push(Value::Text(id.to_string()));
        id_condition = format!(" AND c.id = ?{}", values.len());
    }
    values.push(Value::Integer(limit));
    let limit_mark = format!("?{}", values.len());
    let channels_in = channel_marks.join(", ");
    let sql = format!(
        "WITH last_in AS MATERIALIZED (
           SELECT c.id, c.version,
                  (SELECT m.created_at FROM messages m
                    WHERE m.org_id = c.org_id AND m.conversation_id = c.id
                      AND m.direction = 'in' AND m.role = 'user'
                    ORDER BY m.created_at DESC LIMIT 1) AS last_customer_at
             FROM conversations c INDEXED BY ix_conversations_status
            WHERE c.org_id = ?1
              AND c.status IN ('open', 'transferred')
              AND c.channel IN ({channels_in})
              AND c.channel NOT IN ('internal', 'assistant', 'test', 'site')
              AND (c.assigned_at IS NULL OR c.assigned_at < ?2){id_condition}
         )
         SELECT l.id, l.version, l.last_customer_at
           FROM last_in l
          WHERE l.last_customer_at IS NOT NULL
            AND l.last_customer_at < ?2
            AND EXISTS (SELECT 1 FROM messages m WHERE m.org_id = ?1 AND m.conversation_id = l.id
                          AND m.direction = 'out' AND m.created_at >= l.last_customer_at)
            AND NOT EXISTS (SELECT 1 FROM messages m WHERE m.org_id = ?1 AND m.conversation_id = l.id
                          AND m.direction = 'out' AND m.origin IN ('human', 'device')
                          AND m.created_at >= ?2)
            AND NOT EXISTS (SELECT 1 FROM turns t WHERE t.org_id = ?1 AND t.conversation_id = l.id
                          AND t.state = 'running')
            AND NOT EXISTS (SELECT 1 FROM outbox o WHERE o.org_id = ?1 AND o.conversation_id = l.id
                          AND o.state IN ('pending', 'sending'))
          ORDER BY l.last_customer_at ASC, l.id ASC
          LIMIT {limit_mark}"
    );
    Some((sql, values))
}

impl AutoClose<'_> {
    pub fn candidates(
        &self,
        org: OrgId,
        cutoff: i64,
        channels: &[String],
        limit: u32,
    ) -> TransitionOutcome<Vec<AutoCloseCandidate>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let Some((sql, values)) = candidates_query(&org, cutoff, channels, None, i64::from(limit))
        else {
            return Ok(Vec::new());
        };
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&sql)?;
            let rows = statement.query_map(rusqlite::params_from_iter(values.iter()), |row| {
                Ok(AutoCloseCandidate {
                    id: super::column_id(row, 0)?,
                    version: super::column_u64(row, 1)?,
                    last_customer_at: row.get(2)?,
                })
            })?;
            let mut candidates = Vec::new();
            for row in rows {
                candidates.push(row?);
            }
            Ok(candidates)
        })
    }

    pub fn close_inactive(
        &self,
        org: OrgId,
        id: ConversationId,
        cutoff: i64,
        channels: &[String],
        inactivity_minutes: u32,
        now: i64,
    ) -> TransitionOutcome<bool> {
        let channels = channels.to_vec();
        let metrics = self.0.execution_metrics();
        self.0.write(move |conn| {
            let Some((sql, values)) = candidates_query(&org, cutoff, &channels, Some(id), 1) else {
                return Ok(false);
            };
            let last_customer_at: Option<i64> = conn
                .query_row(&sql, rusqlite::params_from_iter(values.iter()), |row| {
                    row.get(2)
                })
                .optional()?;
            let Some(last_customer_at) = last_customer_at else {
                return Ok(false);
            };
            close_conversation_conn(
                conn,
                &org.to_string(),
                &id.to_string(),
                CloseSource::Inactivity {
                    inactivity_minutes,
                    last_customer_at,
                },
                now,
                metrics.as_ref(),
            )
        })
    }
}
