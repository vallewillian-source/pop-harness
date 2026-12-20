use poph_types::{AdminTokenId, OrgId};
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::model::{Audience, Level, Page, TokenAdmin};
use crate::repos::{column_id, id_optional};

const COLUMNS: &str =
    "id, org_id, label, token_hash, created_at, revoked_at, access_level, audience";

pub struct Tokens<'a>(pub(crate) &'a Store);

impl Tokens<'_> {
    pub fn create(
        &self,
        org: Option<OrgId>,
        label: &str,
        hash: &str,
    ) -> TransitionOutcome<TokenAdmin> {
        self.create_with_access(org, label, hash, None, Audience::Api)
    }

    pub fn create_with_access(
        &self,
        org: Option<OrgId>,
        label: &str,
        hash: &str,
        access_level: Option<Level>,
        audience: Audience,
    ) -> TransitionOutcome<TokenAdmin> {
        if org.is_none() && (access_level.is_some() || audience != Audience::Api) {
            return Err(StoreError::Domain(poph_types::DomainError::Validation {
                field: "audience",
                reason: "only an org token carries an access level or the mcp audience".to_owned(),
            }));
        }
        let id = AdminTokenId::generate();
        let now = self.0.now();
        let text_id = id.to_string();
        let text_org = org.map(|org| org.to_string());
        let label = label.to_owned();
        let hash = hash.to_owned();
        let level_text = access_level.map(Level::as_text);
        let audience_text = audience.as_text();
        let kept = label.clone();
        let stored_hash = hash.clone();
        self.0.write(move |conn| {
            conn.execute(
                "INSERT INTO admin_tokens
                    (id, org_id, label, token_hash, created_at, revoked_at, access_level, audience)
                 VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6, ?7)",
                params![
                    text_id,
                    text_org,
                    label,
                    hash,
                    now,
                    level_text,
                    audience_text
                ],
            )
            .map_err(|error| StoreError::from_write("token_hash", error))?;
            Ok(())
        })?;
        Ok(TokenAdmin {
            id,
            org_id: org,
            label: kept,
            hash: stored_hash,
            created_at: now,
            revoked_at: None,
            access_level,
            audience,
        })
    }

    pub fn get(&self, org: OrgId, id: AdminTokenId) -> TransitionOutcome<TokenAdmin> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let located = self.0.read(move |conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS} FROM admin_tokens WHERE org_id = ?1 AND id = ?2"),
                params![text_org, text_id],
                row,
            )
            .optional()
            .map_err(StoreError::from)
        })?;
        super::require(located, "admin token", &id.to_string())
    }

    pub fn by_hash(&self, hash: &str) -> TransitionOutcome<Option<TokenAdmin>> {
        let hash = hash.to_owned();
        self.0.read(move |conn| {
            conn.query_row(
                &format!(
                    "SELECT {COLUMNS} FROM admin_tokens
                      WHERE token_hash = ?1 AND revoked_at IS NULL"
                ),
                params![hash],
                row,
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    pub fn by_id(&self, id: AdminTokenId) -> TransitionOutcome<Option<TokenAdmin>> {
        let text_id = id.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS} FROM admin_tokens WHERE id = ?1"),
                params![text_id],
                row,
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    pub fn list(&self, org: OrgId, page: Page) -> TransitionOutcome<Vec<TokenAdmin>> {
        self.list_by_audience(org, page, None)
    }

    pub fn list_by_audience(
        &self,
        org: OrgId,
        page: Page,
        audience: Option<Audience>,
    ) -> TransitionOutcome<Vec<TokenAdmin>> {
        let text_org = org.to_string();
        let after = page.after.map(|id| id.to_string());
        let limit = i64::from(page.limit);
        let audience = audience.map(|audience| audience.as_text().to_owned());
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS} FROM admin_tokens
                  WHERE org_id = ?1 AND (?2 IS NULL OR id > ?2)
                    AND (?4 IS NULL OR audience = ?4)
                  ORDER BY id LIMIT ?3"
            ))?;
            let rows = statement.query_map(params![text_org, after, limit, audience], row)?;
            let mut tokens = Vec::new();
            for row in rows {
                tokens.push(row?);
            }
            Ok(tokens)
        })
    }

    pub fn revoke(&self, org: OrgId, id: AdminTokenId) -> TransitionOutcome<()> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_id = id.to_string();
        self.0.write(move |conn| {
            conn.execute(
                "UPDATE admin_tokens SET revoked_at = COALESCE(revoked_at, ?3)
                  WHERE id = ?1 AND org_id = ?2",
                params![text_id, text_org, now],
            )
            .map(|_| ())
            .map_err(StoreError::from)
        })?;
        Ok(())
    }
}

fn row(row: &Row<'_>) -> rusqlite::Result<TokenAdmin> {
    let level_text: Option<String> = row.get(6)?;
    let audience_text: String = row.get(7)?;
    Ok(TokenAdmin {
        id: column_id(row, 0)?,
        org_id: id_optional(row, 1)?,
        label: row.get(2)?,
        hash: row.get(3)?,
        created_at: row.get(4)?,
        revoked_at: row.get(5)?,
        access_level: level_from_column(level_text, 6)?,
        audience: audience_from_column(audience_text, 7)?,
    })
}

fn level_from_column(value: Option<String>, index: usize) -> rusqlite::Result<Option<Level>> {
    match value {
        None => Ok(None),
        Some(text) => Level::from_text(&text).map(Some).ok_or_else(|| {
            rusqlite::Error::FromSqlConversionFailure(
                index,
                rusqlite::types::Type::Text,
                Box::new(StoreError::Internal(format!(
                    "unknown token access level in the database: `{text}`"
                ))),
            )
        }),
    }
}

fn audience_from_column(value: String, index: usize) -> rusqlite::Result<Audience> {
    Audience::from_text(&value).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            index,
            rusqlite::types::Type::Text,
            Box::new(StoreError::Internal(format!(
                "unknown token audience in the database: `{value}`"
            ))),
        )
    })
}
