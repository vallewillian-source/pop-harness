use poph_types::{DomainError, FileId, FlowId, OrgId};
use rusqlite::{OptionalExtension, Row, params};
use serde_json::Value;

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::repos::{belongs, column_id, column_u64};

const COLUMNS: &str = "org_id, file_id, version, status, reason, signed, pages_json, fields_json, \
    updated_by, created_at, updated_at";

const ENTITY: &str = "document template";
const LIBRARY_ENTITY: &str = "agent library file";

pub const LIMIT_DOCUMENT_FIELDS: usize = 100;
pub const LIMIT_DOCUMENT_ACTOR: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentStatus {
    Ready,
    Unsupported,
}

impl DocumentStatus {
    pub fn as_text(self) -> &'static str {
        match self {
            DocumentStatus::Ready => "ready",
            DocumentStatus::Unsupported => "unsupported",
        }
    }

    pub fn from_text(value: &str) -> TransitionOutcome<Self> {
        match value {
            "ready" => Ok(DocumentStatus::Ready),
            "unsupported" => Ok(DocumentStatus::Unsupported),
            other => Err(StoreError::Internal(format!(
                "unknown document status in the database: `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentReason {
    Encrypted,
    Damaged,
    NotPdf,
    TooManyPages,
}

impl DocumentReason {
    pub fn as_text(self) -> &'static str {
        match self {
            DocumentReason::Encrypted => "encrypted",
            DocumentReason::Damaged => "damaged",
            DocumentReason::NotPdf => "not_pdf",
            DocumentReason::TooManyPages => "too_many_pages",
        }
    }

    pub fn from_text(value: &str) -> TransitionOutcome<Self> {
        match value {
            "encrypted" => Ok(DocumentReason::Encrypted),
            "damaged" => Ok(DocumentReason::Damaged),
            "not_pdf" => Ok(DocumentReason::NotPdf),
            "too_many_pages" => Ok(DocumentReason::TooManyPages),
            other => Err(StoreError::Internal(format!(
                "unknown document reason in the database: `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentTemplate {
    pub org_id: OrgId,
    pub file_id: FileId,
    pub version: u64,
    pub status: DocumentStatus,
    pub reason: Option<DocumentReason>,
    pub signed: bool,
    pub pages_json: String,
    pub fields_json: String,
    pub updated_by: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentTemplateDraft {
    pub status: DocumentStatus,
    pub reason: Option<DocumentReason>,
    pub signed: bool,
    pub pages_json: String,
    pub fields_json: String,
    pub updated_by: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentFlowUsage {
    pub flow_id: FlowId,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocumentUsage {
    pub flows: Vec<DocumentFlowUsage>,
    pub active_executions: u64,
}

impl DocumentUsage {
    pub fn in_use(&self) -> bool {
        !self.flows.is_empty() || self.active_executions > 0
    }
}

pub struct DocumentTemplates<'a>(pub(crate) &'a Store);

impl DocumentTemplates<'_> {
    pub fn get(&self, org: OrgId, file_id: FileId) -> TransitionOutcome<Option<DocumentTemplate>> {
        let text_org = org.to_string();
        let text_file = file_id.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                &format!(
                    "SELECT {COLUMNS} FROM document_templates WHERE org_id = ?1 AND file_id = ?2"
                ),
                params![text_org, text_file],
                row,
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    pub fn save(
        &self,
        org: OrgId,
        file_id: FileId,
        expected_version: u64,
        draft: DocumentTemplateDraft,
    ) -> TransitionOutcome<DocumentTemplate> {
        let pages_json = validate_array(&draft.pages_json, "pages_json")?;
        let fields_json = validate_fields(&draft.fields_json)?;
        let updated_by = validate_actor(&draft.updated_by)?;
        match (draft.status, draft.reason) {
            (DocumentStatus::Unsupported, None) => {
                return Err(StoreError::Domain(DomainError::Validation {
                    field: "reason",
                    reason: "an unsupported document needs a reason".to_owned(),
                }));
            }
            (DocumentStatus::Ready, Some(_)) => {
                return Err(StoreError::Domain(DomainError::Validation {
                    field: "reason",
                    reason: "a ready document does not carry a reason".to_owned(),
                }));
            }
            _ => {}
        }
        let status = draft.status.as_text();
        let reason = draft.reason.map(DocumentReason::as_text);
        let signed = i64::from(draft.signed);
        let now = self.0.now();
        let text_org = org.to_string();
        let text_file = file_id.to_string();
        self.0.write(move |conn| {
            belongs(conn, "file_library", LIBRARY_ENTITY, &text_org, &text_file)?;
            let current: Option<i64> = conn
                .query_row(
                    "SELECT version FROM document_templates WHERE org_id = ?1 AND file_id = ?2",
                    params![text_org, text_file],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            let columns = [
                ("status", "status"),
                ("reason", "reason"),
                ("signed", "signed"),
                ("pages_json", "pages_json"),
                ("fields_json", "fields_json"),
                ("updated_by", "updated_by"),
            ];
            match current {
                Some(version) => {
                    let current = version.max(0) as u64;
                    if current != expected_version {
                        return Err(StoreError::Domain(DomainError::VersionConflict {
                            entity: ENTITY,
                            id: text_file,
                            expected: expected_version,
                            current,
                        }));
                    }
                    conn.execute(
                        "UPDATE document_templates
                            SET status = ?3, reason = ?4, signed = ?5, pages_json = ?6,
                                fields_json = ?7, updated_by = ?8, version = version + 1,
                                updated_at = ?9
                          WHERE org_id = ?1 AND file_id = ?2",
                        params![
                            text_org,
                            text_file,
                            status,
                            reason,
                            signed,
                            pages_json,
                            fields_json,
                            updated_by,
                            now
                        ],
                    )
                    .map_err(|error| StoreError::from_write_with("status", &columns, error))?;
                }
                None => {
                    if expected_version != 0 {
                        return Err(StoreError::Domain(DomainError::VersionConflict {
                            entity: ENTITY,
                            id: text_file,
                            expected: expected_version,
                            current: 0,
                        }));
                    }
                    conn.execute(
                        "INSERT INTO document_templates
                            (org_id, file_id, version, status, reason, signed, pages_json,
                             fields_json, updated_by, created_at, updated_at)
                         VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)",
                        params![
                            text_org,
                            text_file,
                            status,
                            reason,
                            signed,
                            pages_json,
                            fields_json,
                            updated_by,
                            now
                        ],
                    )
                    .map_err(|error| StoreError::from_write_with("status", &columns, error))?;
                }
            }
            Ok(())
        })?;
        self.get(org, file_id)?.ok_or_else(|| {
            StoreError::Internal(format!(
                "the document template of file {file_id} disappeared after the write"
            ))
        })
    }

    pub fn usage(&self, org: OrgId, file_id: FileId) -> TransitionOutcome<DocumentUsage> {
        let text_org = org.to_string();
        let text_file = file_id.to_string();
        self.0.read(move |conn| {
            belongs(conn, "file_library", LIBRARY_ENTITY, &text_org, &text_file)?;
            let mut statement = conn
                .prepare(
                    "SELECT f.id, f.name
                       FROM flows f
                       JOIN flow_revisions r
                         ON r.org_id = f.org_id AND r.flow_id = f.id
                        AND r.number = f.current_revision
                       JOIN flow_revision_documents d
                         ON d.org_id = r.org_id AND d.revision_id = r.id
                      WHERE f.org_id = ?1 AND f.status = 'active' AND d.file_id = ?2
                     UNION
                     SELECT f.id, f.name
                       FROM flow_executions e
                       JOIN flow_revision_documents d
                         ON d.org_id = e.org_id AND d.revision_id = e.revision_id
                       JOIN flows f
                         ON f.org_id = e.org_id AND f.id = e.flow_id
                      WHERE e.org_id = ?1 AND e.status = 'active' AND d.file_id = ?2
                     ORDER BY 2, 1",
                )
                .map_err(StoreError::from)?;
            let rows = statement
                .query_map(params![text_org, text_file], |row| {
                    Ok(DocumentFlowUsage {
                        flow_id: column_id(row, 0)?,
                        name: row.get(1)?,
                    })
                })
                .map_err(StoreError::from)?;
            let mut flows = Vec::new();
            for row in rows {
                flows.push(row.map_err(StoreError::from)?);
            }
            let active_executions: i64 = conn
                .query_row(
                    "SELECT COUNT(DISTINCT e.id)
                       FROM flow_executions e
                       JOIN flow_revision_documents d
                         ON d.org_id = e.org_id AND d.revision_id = e.revision_id
                      WHERE e.org_id = ?1 AND e.status = 'active' AND d.file_id = ?2",
                    params![text_org, text_file],
                    |row| row.get(0),
                )
                .map_err(StoreError::from)?;
            Ok(DocumentUsage {
                flows,
                active_executions: active_executions.max(0) as u64,
            })
        })
    }
}

fn row(row: &Row<'_>) -> rusqlite::Result<DocumentTemplate> {
    let status_text: String = row.get(3)?;
    let reason_text: Option<String> = row.get(4)?;
    Ok(DocumentTemplate {
        org_id: column_id(row, 0)?,
        file_id: column_id(row, 1)?,
        version: column_u64(row, 2)?,
        status: DocumentStatus::from_text(&status_text).map_err(|error| convert(3, error))?,
        reason: reason_text
            .as_deref()
            .map(DocumentReason::from_text)
            .transpose()
            .map_err(|error| convert(4, error))?,
        signed: row.get::<_, i64>(5)? != 0,
        pages_json: row.get(6)?,
        fields_json: row.get(7)?,
        updated_by: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

fn convert(index: usize, error: StoreError) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, Box::new(error))
}

fn validate_actor(value: &str) -> TransitionOutcome<String> {
    let clean = value.trim().to_owned();
    if clean.is_empty() {
        return Err(StoreError::Domain(DomainError::Validation {
            field: "updated_by",
            reason: "cannot be empty".to_owned(),
        }));
    }
    if clean.chars().count() > LIMIT_DOCUMENT_ACTOR {
        return Err(StoreError::Domain(DomainError::Validation {
            field: "updated_by",
            reason: format!("use at most {LIMIT_DOCUMENT_ACTOR} characters"),
        }));
    }
    Ok(clean)
}

fn validate_array(value: &str, field: &'static str) -> TransitionOutcome<String> {
    let clean = value.trim().to_owned();
    let parsed: Value = serde_json::from_str(&clean).map_err(|_| {
        StoreError::Domain(DomainError::Validation {
            field,
            reason: "must be a JSON array".to_owned(),
        })
    })?;
    if !parsed.is_array() {
        return Err(StoreError::Domain(DomainError::Validation {
            field,
            reason: "must be a JSON array".to_owned(),
        }));
    }
    Ok(clean)
}

fn validate_fields(value: &str) -> TransitionOutcome<String> {
    let clean = validate_array(value, "fields_json")?;
    let parsed: Vec<Value> = serde_json::from_str(&clean).map_err(|_| {
        StoreError::Domain(DomainError::Validation {
            field: "fields_json",
            reason: "must be a JSON array".to_owned(),
        })
    })?;
    if parsed.len() > LIMIT_DOCUMENT_FIELDS {
        return Err(StoreError::Domain(DomainError::Validation {
            field: "fields_json",
            reason: format!("use at most {LIMIT_DOCUMENT_FIELDS} fields"),
        }));
    }
    Ok(clean)
}
