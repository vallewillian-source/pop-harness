use poph_types::{AttachmentId, DomainError, OrgId};
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::repos::{belongs, column_id};

const COLUMNS: &str = "org_id, code_hash, attachment_id, created_at, expires_at";

const ATTACHMENT_ENTITY: &str = "attachment";

pub const LENGTH_CODE_HASH: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentLink {
    pub org_id: OrgId,
    pub code_hash: String,
    pub attachment_id: AttachmentId,
    pub created_at: i64,
    pub expires_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDocumentLink {
    pub attachment_id: AttachmentId,
    pub code_hash: String,
    pub expires_at: i64,
}

pub struct DocumentLinks<'a>(pub(crate) &'a Store);

impl DocumentLinks<'_> {
    pub fn create(&self, org: OrgId, new: NewDocumentLink) -> TransitionOutcome<DocumentLink> {
        let code_hash = validate_code_hash(&new.code_hash)?;
        let now = self.0.now();
        if new.expires_at <= now {
            return Err(StoreError::Domain(DomainError::Validation {
                field: "expires_at",
                reason: "must be in the future".to_owned(),
            }));
        }
        let text_org = org.to_string();
        let text_attachment = new.attachment_id.to_string();
        let expires_at = new.expires_at;
        let stored_hash = code_hash.clone();
        self.0.write(move |conn| {
            belongs(
                conn,
                "attachments",
                ATTACHMENT_ENTITY,
                &text_org,
                &text_attachment,
            )?;
            conn.execute(
                "INSERT INTO document_links
                    (org_id, code_hash, attachment_id, created_at, expires_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![text_org, stored_hash, text_attachment, now, expires_at],
            )
            .map_err(|error| {
                StoreError::from_write_with(
                    "code_hash",
                    &[
                        ("code_hash", "code_hash"),
                        ("attachment_id", "attachment_id"),
                        ("expires_at", "expires_at"),
                    ],
                    error,
                )
            })?;
            Ok(())
        })?;
        self.get(org, &code_hash)?.ok_or_else(|| {
            StoreError::Internal(format!(
                "the document link {code_hash} disappeared after the write"
            ))
        })
    }

    pub fn get(&self, org: OrgId, code_hash: &str) -> TransitionOutcome<Option<DocumentLink>> {
        let text_org = org.to_string();
        let code_hash = code_hash.trim().to_ascii_lowercase();
        self.0.read(move |conn| {
            conn.query_row(
                &format!(
                    "SELECT {COLUMNS} FROM document_links WHERE org_id = ?1 AND code_hash = ?2"
                ),
                params![text_org, code_hash],
                row,
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    pub fn resolve(&self, code_hash: &str, now: i64) -> TransitionOutcome<Option<DocumentLink>> {
        let code_hash = code_hash.trim().to_ascii_lowercase();
        self.0.read(move |conn| {
            conn.query_row(
                &format!(
                    "SELECT {COLUMNS} FROM document_links WHERE code_hash = ?1 AND expires_at > ?2"
                ),
                params![code_hash, now],
                row,
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    pub fn revoke(&self, org: OrgId, code_hash: &str) -> TransitionOutcome<bool> {
        let text_org = org.to_string();
        let code_hash = code_hash.trim().to_ascii_lowercase();
        let removed = self.0.write(move |conn| {
            conn.execute(
                "DELETE FROM document_links WHERE org_id = ?1 AND code_hash = ?2",
                params![text_org, code_hash],
            )
            .map_err(StoreError::from)
        })?;
        Ok(removed > 0)
    }

    pub fn purge_expired(&self, org: OrgId, now: i64) -> TransitionOutcome<u64> {
        let text_org = org.to_string();
        let removed = self.0.write(move |conn| {
            conn.execute(
                "DELETE FROM document_links WHERE org_id = ?1 AND expires_at <= ?2",
                params![text_org, now],
            )
            .map_err(StoreError::from)
        })?;
        Ok(removed as u64)
    }
}

fn row(row: &Row<'_>) -> rusqlite::Result<DocumentLink> {
    Ok(DocumentLink {
        org_id: column_id(row, 0)?,
        code_hash: row.get(1)?,
        attachment_id: column_id(row, 2)?,
        created_at: row.get(3)?,
        expires_at: row.get(4)?,
    })
}

fn validate_code_hash(value: &str) -> TransitionOutcome<String> {
    let clean = value.trim().to_ascii_lowercase();
    let valid = clean.len() == LENGTH_CODE_HASH
        && clean.chars().all(|character| character.is_ascii_hexdigit());
    if !valid {
        return Err(StoreError::Domain(DomainError::Validation {
            field: "code_hash",
            reason: "must be the hexadecimal hash (64 characters)".to_owned(),
        }));
    }
    Ok(clean)
}
