use std::collections::HashSet;

use poph_types::OrgId;
use serde::Serialize;
use serde_json::json;

use crate::blobs::{find_orphans, remove};
use crate::config::{cutoff_ms, days_of_org};
use crate::error::RetentionError;
use crate::warehouse::{DatabaseSweep, OrgRetention, Warehouse};

pub const BLOB_GRACE_MS: i64 = 3_600_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub now_ms: i64,
    pub default_days: u32,
    pub blob_grace_ms: i64,
    pub simulate: bool,
    pub actor_kind: String,
}

impl Options {
    pub fn new(now_ms: i64, default_days: u32, simulate: bool, actor_kind: &str) -> Self {
        Self {
            now_ms,
            default_days,
            blob_grace_ms: BLOB_GRACE_MS,
            simulate,
            actor_kind: actor_kind.to_owned(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Situation {
    #[serde(rename = "varrida")]
    Swept,
    #[serde(rename = "ignorada")]
    Skipped,
    #[serde(rename = "erro")]
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OrgReport {
    pub org_id: String,
    pub slug: String,
    pub situation: Situation,
    pub days: Option<u32>,
    #[serde(rename = "corte_ms")]
    pub cutoff_ms: Option<i64>,
    #[serde(rename = "banco")]
    pub database: Option<DatabaseSweep>,
    #[serde(rename = "arquivos_sem_dono")]
    pub orphan_files: Vec<String>,
    #[serde(rename = "arquivos_apagados")]
    pub deleted_files: u64,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExecutionReport {
    #[serde(rename = "agora_ms")]
    pub now_ms: i64,
    #[serde(rename = "simulacao")]
    pub simulation: bool,
    pub orgs: Vec<OrgReport>,
}

pub fn run_org(
    warehouse: &dyn Warehouse,
    id: OrgId,
    options: &Options,
) -> Result<OrgReport, RetentionError> {
    let org = warehouse.org(id)?;
    Ok(sweep_one(warehouse, &org, options))
}

pub fn run_all(
    warehouse: &dyn Warehouse,
    options: &Options,
) -> Result<ExecutionReport, RetentionError> {
    let orgs = warehouse.orgs()?;
    let orgs = orgs
        .iter()
        .map(|org| sweep_one(warehouse, org, options))
        .collect();
    Ok(ExecutionReport {
        now_ms: options.now_ms,
        simulation: options.simulate,
        orgs,
    })
}

fn sweep_one(warehouse: &dyn Warehouse, org: &OrgRetention, options: &Options) -> OrgReport {
    let base = |situation: Situation, reason: Option<String>| OrgReport {
        org_id: org.id.to_string(),
        slug: org.slug.clone(),
        situation,
        days: None,
        cutoff_ms: None,
        database: None,
        orphan_files: Vec::new(),
        deleted_files: 0,
        reason,
    };

    let days = match days_of_org(&org.slug, &org.config_json, options.default_days) {
        Ok(days) => days,
        Err(error) => return base(Situation::Failed, Some(error.to_string())),
    };
    let Some(cutoff) = cutoff_ms(options.now_ms, days) else {
        let mut report = base(
            Situation::Skipped,
            Some("retention 0: nothing is deleted in this org".to_owned()),
        );
        report.days = Some(days);
        return report;
    };

    let database = match warehouse.sweep(org.id, cutoff, options.simulate) {
        Ok(database) => database,
        Err(error) => {
            let mut report = base(Situation::Failed, Some(error.to_string()));
            report.days = Some(days);
            report.cutoff_ms = Some(cutoff);
            return report;
        }
    };

    let mut reasons = Vec::new();
    let referenced: HashSet<String> = database.referenced_hashes.iter().cloned().collect();
    let folder = warehouse.blob_folder(org.id);
    let file_cutoff = options.now_ms.saturating_sub(options.blob_grace_ms);
    let orphans = match find_orphans(&folder, &referenced, file_cutoff) {
        Ok(orphans) => orphans,
        Err(error) => {
            reasons.push(error.to_string());
            Vec::new()
        }
    };

    let mut deleted = 0_u64;
    if !options.simulate {
        for orphan in &orphans {
            match remove(orphan) {
                Ok(()) => deleted += 1,
                Err(error) => reasons.push(error.to_string()),
            }
        }
    }

    let detail = json!({
        "simulacao": options.simulate,
        "dias": days,
        "corte_ms": cutoff,
        "mensagens": database.messages,
        "anexos": database.attachments,
        "turnos": database.turns,
        "inbox": database.inbox,
        "outbox": database.outbox,
        "conversas": database.conversations,
        "arquivos_sem_dono": orphans.len(),
        "arquivos_apagados": deleted,
    });
    if let Err(error) = warehouse.record_audit(org.id, &options.actor_kind, &detail.to_string()) {
        reasons.push(format!("audit not recorded: {error}"));
    }

    let situation = if reasons.is_empty() {
        Situation::Swept
    } else {
        Situation::Failed
    };
    OrgReport {
        org_id: org.id.to_string(),
        slug: org.slug.clone(),
        situation,
        days: Some(days),
        cutoff_ms: Some(cutoff),
        database: Some(database),
        orphan_files: orphans.into_iter().map(|o| o.nome).collect(),
        deleted_files: deleted,
        reason: if reasons.is_empty() {
            None
        } else {
            Some(reasons.join("; "))
        },
    }
}
