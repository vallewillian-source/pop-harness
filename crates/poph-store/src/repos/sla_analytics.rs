use crate::{
    Store,
    error::{StoreError, TransitionOutcome},
};
use poph_types::OrgId;
use rusqlite::params;

#[derive(Debug, Clone)]
pub struct SlaItem {
    pub case_id: String,
    pub conversation_id: Option<String>,
    pub channel: String,
    pub peer: Option<String>,
    pub client_name: Option<String>,
    pub current_step_key: Option<String>,
    pub age_ms: i64,
    pub idle_ms: i64,
}
#[derive(Debug, Clone)]
pub struct SlaReport {
    pub ages: Vec<i64>,
    pub stale_items: Vec<SlaItem>,
}
pub struct SlaAnalytics<'a>(pub(crate) &'a Store);
impl SlaAnalytics<'_> {
    pub fn report(
        &self,
        org: OrgId,
        to: i64,
        now: i64,
        limit: usize,
    ) -> TransitionOutcome<SlaReport> {
        let org = org.to_string();
        self.0.read(move |conn| {
            let tx = conn.unchecked_transaction().map_err(StoreError::from)?;
            let mut items = Vec::new();
            {
                let mut stmt = tx.prepare("SELECT f.id,f.conversation_id,COALESCE(c.channel,f.channel),f.external_peer,c.client_name,(SELECT e.current_node FROM flow_executions e WHERE e.org_id=f.org_id AND e.case_id=f.id AND e.status='active'),f.opened_at,COALESCE((SELECT MAX(v.created_at) FROM case_events v WHERE v.org_id=f.org_id AND v.case_id=f.id),f.opened_at) FROM cases f LEFT JOIN conversations c ON c.org_id=f.org_id AND c.id=f.conversation_id WHERE f.org_id=?1 AND f.status='open' AND f.opened_at<?2 AND (c.id IS NULL OR c.personal_owner_id IS NULL)").map_err(StoreError::from)?;
                let mut rows = stmt.query(params![org,to]).map_err(StoreError::from)?;
                while let Some(row) = rows.next().map_err(StoreError::from)? {
                    let opened: i64 = row.get(6).map_err(StoreError::from)?;
                    let last: i64 = row.get(7).map_err(StoreError::from)?;
                    items.push(SlaItem { case_id: row.get(0).map_err(StoreError::from)?, conversation_id: row.get(1).map_err(StoreError::from)?, channel: row.get(2).map_err(StoreError::from)?, peer: row.get(3).map_err(StoreError::from)?, client_name: row.get(4).map_err(StoreError::from)?, current_step_key: row.get(5).map_err(StoreError::from)?, age_ms: now.saturating_sub(opened), idle_ms: now.saturating_sub(last) });
                }
            }
            tx.commit().map_err(StoreError::from)?;
            let ages = items.iter().map(|i| i.age_ms).collect();
            items.sort_by(|a,b| b.idle_ms.cmp(&a.idle_ms).then(b.age_ms.cmp(&a.age_ms)).then(b.case_id.cmp(&a.case_id)));
            items.truncate(limit);
            Ok(SlaReport { ages, stale_items: items })
        })
    }
}
