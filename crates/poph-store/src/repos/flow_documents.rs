use poph_types::{DomainError, FileId, OrgId, RevisionId};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::repos::{LIMIT_NAME_FILE, belongs, column_id, require};

const COLUMNS: &str = "org_id, revision_id, component_id, file_id, sha256, name, fields_json, \
    created_at";

pub const ENTITY: &str = "flow revision document";
pub const LIMIT_COMPONENT_ID: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowRevisionDocument {
    pub org_id: OrgId,
    pub revision_id: RevisionId,
    pub component_id: String,
    pub file_id: FileId,
    pub sha256: String,
    pub name: String,
    pub fields_json: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewFlowRevisionDocument {
    pub component_id: String,
    pub file_id: FileId,
    pub sha256: String,
    pub name: String,
    pub fields_json: String,
}

pub struct FlowDocuments<'a>(pub(crate) &'a Store);

impl FlowDocuments<'_> {
    pub fn save(
        &self,
        org: OrgId,
        revision_id: RevisionId,
        documents: Vec<NewFlowRevisionDocument>,
    ) -> TransitionOutcome<Vec<FlowRevisionDocument>> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_revision = revision_id.to_string();
        self.0.write(move |conn| {
            insert_documents(conn, &text_org, &text_revision, &documents, now)?;
            read_list(conn, &text_org, &text_revision)
        })
    }

    pub fn get(
        &self,
        org: OrgId,
        revision_id: RevisionId,
        component_id: &str,
    ) -> TransitionOutcome<FlowRevisionDocument> {
        let text_org = org.to_string();
        let text_revision = revision_id.to_string();
        let component = component_id.trim().to_owned();
        let found = self.0.read(move |conn| {
            conn.query_row(
                &format!(
                    "SELECT {COLUMNS} FROM flow_revision_documents
                      WHERE org_id = ?1 AND revision_id = ?2 AND component_id = ?3"
                ),
                params![text_org, text_revision, component],
                row,
            )
            .optional()
            .map_err(StoreError::from)
        })?;
        require(found, ENTITY, &format!("{revision_id}:{component_id}"))
    }

    pub fn list(
        &self,
        org: OrgId,
        revision_id: RevisionId,
    ) -> TransitionOutcome<Vec<FlowRevisionDocument>> {
        let text_org = org.to_string();
        let text_revision = revision_id.to_string();
        self.0
            .read(move |conn| read_list(conn, &text_org, &text_revision))
    }
}

pub(crate) fn insert_documents(
    conn: &Connection,
    org: &str,
    revision_id: &str,
    documents: &[NewFlowRevisionDocument],
    now: i64,
) -> TransitionOutcome<()> {
    belongs(conn, "flow_revisions", "flow revision", org, revision_id)?;
    let columns = [("component_id", "component_id")];
    for document in documents {
        let component_id = validate_component_id(&document.component_id)?;
        let sha256 = validate_sha256(&document.sha256)?;
        let name = validate_name(&document.name)?;
        let fields_json = validate_fields(&document.fields_json)?;
        let text_file = document.file_id.to_string();
        belongs(conn, "file_library", "agent library file", org, &text_file)?;
        conn.execute(
            "INSERT INTO flow_revision_documents
                (org_id, revision_id, component_id, file_id, sha256, name, fields_json,
                 created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                org,
                revision_id,
                component_id,
                text_file,
                sha256,
                name,
                fields_json,
                now
            ],
        )
        .map_err(|error| StoreError::from_write_with("component_id", &columns, error))?;
    }
    Ok(())
}

fn read_list(
    conn: &Connection,
    org: &str,
    revision_id: &str,
) -> TransitionOutcome<Vec<FlowRevisionDocument>> {
    let mut statement = conn
        .prepare(&format!(
            "SELECT {COLUMNS} FROM flow_revision_documents
              WHERE org_id = ?1 AND revision_id = ?2
              ORDER BY component_id"
        ))
        .map_err(StoreError::from)?;
    let rows = statement
        .query_map(params![org, revision_id], row)
        .map_err(StoreError::from)?;
    let mut documents = Vec::new();
    for row in rows {
        documents.push(row.map_err(StoreError::from)?);
    }
    Ok(documents)
}

fn row(row: &Row<'_>) -> rusqlite::Result<FlowRevisionDocument> {
    Ok(FlowRevisionDocument {
        org_id: column_id(row, 0)?,
        revision_id: column_id(row, 1)?,
        component_id: row.get(2)?,
        file_id: column_id(row, 3)?,
        sha256: row.get(4)?,
        name: row.get(5)?,
        fields_json: row.get(6)?,
        created_at: row.get(7)?,
    })
}

fn validate_component_id(value: &str) -> TransitionOutcome<String> {
    let clean = value.trim().to_owned();
    if clean.is_empty() {
        return Err(StoreError::Domain(DomainError::Validation {
            field: "component_id",
            reason: "cannot be empty".to_owned(),
        }));
    }
    if clean.chars().count() > LIMIT_COMPONENT_ID {
        return Err(StoreError::Domain(DomainError::Validation {
            field: "component_id",
            reason: format!("use at most {LIMIT_COMPONENT_ID} characters"),
        }));
    }
    Ok(clean)
}

fn validate_name(value: &str) -> TransitionOutcome<String> {
    let clean = value.trim().to_owned();
    if clean.is_empty() {
        return Err(StoreError::Domain(DomainError::Validation {
            field: "name",
            reason: "cannot be empty".to_owned(),
        }));
    }
    if clean.chars().count() > LIMIT_NAME_FILE {
        return Err(StoreError::Domain(DomainError::Validation {
            field: "name",
            reason: format!("use at most {LIMIT_NAME_FILE} characters"),
        }));
    }
    Ok(clean)
}

fn validate_sha256(value: &str) -> TransitionOutcome<String> {
    let clean = value.trim().to_ascii_lowercase();
    let valid = clean.len() == 64 && clean.chars().all(|character| character.is_ascii_hexdigit());
    if !valid {
        return Err(StoreError::Domain(DomainError::Validation {
            field: "sha256",
            reason: "must be the hexadecimal hash (64 characters)".to_owned(),
        }));
    }
    Ok(clean)
}

fn validate_fields(value: &str) -> TransitionOutcome<String> {
    let clean = value.trim().to_owned();
    let parsed: Value = serde_json::from_str(&clean).map_err(|_| {
        StoreError::Domain(DomainError::Validation {
            field: "fields_json",
            reason: "must be a JSON array".to_owned(),
        })
    })?;
    if !parsed.is_array() {
        return Err(StoreError::Domain(DomainError::Validation {
            field: "fields_json",
            reason: "must be a JSON array".to_owned(),
        }));
    }
    Ok(clean)
}
