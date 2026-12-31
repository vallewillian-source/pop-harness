use poph_types::OrgId;
use rusqlite::params;

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};

#[derive(Debug, Clone, PartialEq)]
pub struct NodeCount {
    pub node_id: String,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OperationalSummary {
    pub open_cases: u64,
    pub closed_cases: u64,
    pub open_conversations: u64,
    pub avg_resolution_ms: Option<f64>,
    pub active_flow_nodes: Vec<NodeCount>,
}

pub struct Analytics<'a>(pub(crate) &'a Store);

impl Analytics<'_> {
    pub fn operational_summary(
        &self,
        org: OrgId,
        from: i64,
        to: i64,
    ) -> TransitionOutcome<OperationalSummary> {
        let org_text = org.to_string();
        self.0.read(move |conn| {
            let (open, closed, average, open_conversations) = conn
                .query_row(
                    "SELECT
                        (SELECT COUNT(*) FROM cases
                          WHERE org_id = ?1 AND status = 'open' AND opened_at < ?3
                            AND NOT EXISTS (
                                SELECT 1 FROM conversations c
                                 WHERE c.org_id = cases.org_id
                                   AND c.id = cases.conversation_id
                                   AND c.personal_owner_id IS NOT NULL)),
                        (SELECT COUNT(*) FROM cases
                          WHERE org_id = ?1 AND status = 'closed'
                            AND closed_at >= ?2 AND closed_at < ?3
                            AND NOT EXISTS (
                                SELECT 1 FROM conversations c
                                 WHERE c.org_id = cases.org_id
                                   AND c.id = cases.conversation_id
                                   AND c.personal_owner_id IS NOT NULL)),
                        (SELECT AVG(closed_at - opened_at) FROM cases
                          WHERE org_id = ?1 AND status = 'closed'
                            AND closed_at >= ?2 AND closed_at < ?3
                            AND NOT EXISTS (
                                SELECT 1 FROM conversations c
                                 WHERE c.org_id = cases.org_id
                                   AND c.id = cases.conversation_id
                                   AND c.personal_owner_id IS NOT NULL)),
                        (SELECT COUNT(*) FROM conversations
                          WHERE org_id = ?1 AND status IN ('open', 'transferred')
                            AND personal_owner_id IS NULL)",
                    params![org_text, from, to],
                    |row| {
                        Ok((
                            row.get::<_, i64>(0)?.max(0) as u64,
                            row.get::<_, i64>(1)?.max(0) as u64,
                            row.get::<_, Option<f64>>(2)?,
                            row.get::<_, i64>(3)?.max(0) as u64,
                        ))
                    },
                )
                .map_err(StoreError::from)?;

            let mut statement = conn
                .prepare(
                    "SELECT e.current_node, COUNT(*) AS total
                       FROM flow_executions e
                       JOIN cases f ON f.org_id = e.org_id AND f.id = e.case_id
                      WHERE e.org_id = ?1
                        AND e.status = 'active'
                        AND f.status = 'open'
                        AND f.opened_at < ?2
                        AND NOT EXISTS (
                            SELECT 1 FROM conversations c
                             WHERE c.org_id = f.org_id
                               AND c.id = f.conversation_id
                               AND c.personal_owner_id IS NOT NULL)
                      GROUP BY e.current_node
                      ORDER BY total DESC, e.current_node ASC",
                )
                .map_err(StoreError::from)?;
            let nodes = statement
                .query_map(params![org_text, to], |row| {
                    Ok(NodeCount {
                        node_id: row.get(0)?,
                        count: row.get::<_, i64>(1)?.max(0) as u64,
                    })
                })
                .map_err(StoreError::from)?;
            let mut active_flow_nodes = Vec::new();
            for node in nodes {
                active_flow_nodes.push(node.map_err(StoreError::from)?);
            }

            Ok(OperationalSummary {
                open_cases: open,
                closed_cases: closed,
                open_conversations,
                avg_resolution_ms: average,
                active_flow_nodes,
            })
        })
    }
}
