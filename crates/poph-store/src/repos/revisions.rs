use poph_types::{AuditId, DomainError, FlowId, OrgId, RevisionId};
use rusqlite::{Connection, OptionalExtension, Row, params};

use super::flow_documents::insert_documents;
use super::{
    NewFlowRevisionDocument, belongs, column_id, column_u32, column_u64, conflict_or_missing,
    require,
};
use crate::Store;
use crate::backup_document::sha256_hex;
use crate::error::{StoreError, TransitionOutcome};
use crate::model::{FlowRevision, RevisionPublication};

const COLUMNS: &str = "id, org_id, flow_id, number, source, source_sha256, definition_json,
    schema_version, published_at, published_by, resolutions_json";

pub const ACTION_PUBLISH: &str = "flow_publish";

pub const ACTORS_OF_AUDIT: [&str; 5] = ["admin_token", "system", "plugin", "cli", "matrix_user"];

pub const LIMIT_REVISIONS: u32 = 50;

pub struct Revisions<'a>(pub(crate) &'a Store);

impl Revisions<'_> {
    pub fn publish_revision(
        &self,
        org: OrgId,
        flow: FlowId,
        publication: RevisionPublication,
    ) -> TransitionOutcome<FlowRevision> {
        self.publish_revision_with_documents(org, flow, publication, Vec::new())
    }

    pub fn publish_revision_with_documents(
        &self,
        org: OrgId,
        flow: FlowId,
        publication: RevisionPublication,
        documents: Vec<NewFlowRevisionDocument>,
    ) -> TransitionOutcome<FlowRevision> {
        if publication.source.trim().is_empty() {
            return Err(StoreError::Domain(DomainError::Validation {
                field: "source",
                reason: "the published text cannot be empty: it is the source the revision keeps"
                    .to_owned(),
            }));
        }
        let Some(schema_version) = publication.schema_version else {
            return Err(StoreError::Domain(DomainError::Validation {
                field: "schema_version",
                reason: "provide the IR schema version (`docs/reference/flow-language.md` §8): a revision \
                         without it does not enter"
                    .to_owned(),
            }));
        };
        if schema_version == 0 {
            return Err(StoreError::Domain(DomainError::Validation {
                field: "schema_version",
                reason: "the schema version starts at 1".to_owned(),
            }));
        }
        let definition_json = check_ir(&publication.definition_json, schema_version)?;
        let resolutions_json = check_resolutions(&publication.resolutions_json)?;
        let actor_kind = check_actor(&publication.actor_kind)?;
        let actor_id = publication
            .actor_id
            .map(|id| id.trim().to_owned())
            .filter(|id| !id.is_empty());

        let source = publication.source;
        let source_sha256 = sha256_hex(source.as_bytes());
        let expected = publication.expected;
        let expected_i64 = i64::try_from(expected).unwrap_or(i64::MAX);
        let now = self.0.now();
        let text_org = org.to_string();
        let text_flow = flow.to_string();

        self.0.write(move |conn| {
            let advanced = conn
                .execute(
                    "UPDATE flows
                        SET current_revision = COALESCE(current_revision, 0) + 1,
                            draft_source = ?4,
                            version = version + 1
                      WHERE org_id = ?1 AND id = ?2 AND version = ?3",
                    params![text_org, text_flow, expected_i64, source],
                )
                .map_err(|error| StoreError::from_write("draft_source", error))?;
            if advanced == 0 {
                return Err(conflict_or_missing(
                    conn, "flows", "flow", &text_flow, &text_org, expected,
                ));
            }
            let number: i64 = conn
                .query_row(
                    "SELECT current_revision FROM flows WHERE org_id = ?1 AND id = ?2",
                    params![text_org, text_flow],
                    |row| row.get(0),
                )
                .map_err(StoreError::from)?;

            let revision_id = RevisionId::generate();
            let text_revision = revision_id.to_string();
            let detail = serde_json::json!({
                "revisao": number,
                "revision_id": text_revision.clone(),
                "schema_version": schema_version,
                "source_sha256": source_sha256,
            });
            conn.execute(
                "INSERT INTO audit_log
                    (id, org_id, actor_kind, actor_id, action, entity, entity_id, detail_json,
                     created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'flow', ?6, ?7, ?8)",
                params![
                    AuditId::generate().to_string(),
                    text_org,
                    actor_kind,
                    actor_id,
                    ACTION_PUBLISH,
                    text_flow,
                    detail.to_string(),
                    now
                ],
            )
            .map_err(|error| {
                StoreError::from_write_with("actor_kind", &[("actor_kind", "actor_kind")], error)
            })?;

            conn.execute(
                "INSERT INTO flow_revisions
                    (id, org_id, flow_id, number, source, source_sha256, definition_json,
                     schema_version, published_at, published_by, resolutions_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    text_revision,
                    text_org,
                    text_flow,
                    number,
                    source,
                    source_sha256,
                    definition_json,
                    i64::from(schema_version),
                    now,
                    actor_kind,
                    resolutions_json
                ],
            )
            .map_err(|error| StoreError::from_write("number", error))?;
            insert_documents(conn, &text_org, &text_revision, &documents, now)?;

            read_by_number(conn, &text_org, &text_flow, number)?.ok_or_else(|| {
                StoreError::Internal(
                    "the revision was written and did not come back on read".to_owned(),
                )
            })
        })
    }

    pub fn get(&self, org: OrgId, flow: FlowId, number: u64) -> TransitionOutcome<FlowRevision> {
        let text_org = org.to_string();
        let text_flow = flow.to_string();
        let number_i64 = i64::try_from(number).unwrap_or(i64::MAX);
        let found = self.0.read(move |conn| {
            belongs(conn, "flows", "flow", &text_org, &text_flow)?;
            read_by_number(conn, &text_org, &text_flow, number_i64)
        })?;
        require(found, "flow revision", &number.to_string())
    }

    pub fn get_by_id(&self, org: OrgId, revision: RevisionId) -> TransitionOutcome<FlowRevision> {
        let text_org = org.to_string();
        let text_revision = revision.to_string();
        let found = self.0.read(move |conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS} FROM flow_revisions WHERE org_id = ?1 AND id = ?2"),
                params![text_org, text_revision],
                revision_row,
            )
            .optional()
            .map_err(StoreError::from)
        })?;
        require(found, "flow revision", &revision.to_string())
    }

    pub fn current(&self, org: OrgId, flow: FlowId) -> TransitionOutcome<Option<FlowRevision>> {
        let text_org = org.to_string();
        let text_flow = flow.to_string();
        self.0.read(move |conn| {
            let number: Option<Option<i64>> = conn
                .query_row(
                    "SELECT current_revision FROM flows WHERE org_id = ?1 AND id = ?2",
                    params![text_org, text_flow],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            match number {
                None => Err(StoreError::Domain(DomainError::NotFound {
                    entity: "flow",
                    id: text_flow.clone(),
                })),
                Some(None) => Ok(None),
                Some(Some(number)) => read_by_number(conn, &text_org, &text_flow, number)?
                    .map_or_else(
                        || {
                            Err(StoreError::Internal(format!(
                                "the flow {text_flow} points to revision {number}, which does not \
                                 exist"
                            )))
                        },
                        |revision| Ok(Some(revision)),
                    ),
            }
        })
    }

    pub fn list(
        &self,
        org: OrgId,
        flow: FlowId,
        after: Option<u64>,
        limit: u32,
    ) -> TransitionOutcome<Vec<FlowRevision>> {
        let text_org = org.to_string();
        let text_flow = flow.to_string();
        let after = after.map(|number| i64::try_from(number).unwrap_or(i64::MAX));
        let limit = i64::from(limit.clamp(1, 500));
        self.0.read(move |conn| {
            belongs(conn, "flows", "flow", &text_org, &text_flow)?;
            let mut statement = conn
                .prepare(&format!(
                    "SELECT {COLUMNS} FROM flow_revisions
                      WHERE org_id = ?1 AND flow_id = ?2 AND (?3 IS NULL OR number > ?3)
                      ORDER BY number LIMIT ?4"
                ))
                .map_err(StoreError::from)?;
            let rows = statement
                .query_map(params![text_org, text_flow, after, limit], revision_row)
                .map_err(StoreError::from)?;
            let mut revisions = Vec::new();
            for row in rows {
                revisions.push(row.map_err(StoreError::from)?);
            }
            Ok(revisions)
        })
    }
}

fn read_by_number(
    conn: &Connection,
    org: &str,
    flow: &str,
    number: i64,
) -> TransitionOutcome<Option<FlowRevision>> {
    conn.query_row(
        &format!(
            "SELECT {COLUMNS} FROM flow_revisions
              WHERE org_id = ?1 AND flow_id = ?2 AND number = ?3"
        ),
        params![org, flow, number],
        revision_row,
    )
    .optional()
    .map_err(StoreError::from)
}

fn check_ir(definition_json: &str, schema_version: u32) -> TransitionOutcome<String> {
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str(definition_json) else {
        return Err(StoreError::Domain(DomainError::Validation {
            field: "definition_json",
            reason: "the IR enters as a JSON object already validated by the caller".to_owned(),
        }));
    };
    if let Some(declared) = map.get("schema_version") {
        let declared = declared.as_u64();
        if declared != Some(u64::from(schema_version)) {
            return Err(StoreError::Domain(DomainError::Validation {
                field: "schema_version",
                reason: format!(
                    "the IR declares {declared:?} and the publication reports {schema_version}: both \
                     must be the same version"
                ),
            }));
        }
    }
    Ok(definition_json.to_owned())
}

fn check_resolutions(resolutions_json: &str) -> TransitionOutcome<String> {
    let text = resolutions_json.trim();
    if text.is_empty() {
        return Ok("{}".to_owned());
    }
    if !matches!(
        serde_json::from_str::<serde_json::Value>(text),
        Ok(serde_json::Value::Object(_))
    ) {
        return Err(StoreError::Domain(DomainError::Validation {
            field: "resolutions_json",
            reason: "the resolutions enter as a JSON object (e.g. department name → id)".to_owned(),
        }));
    }
    Ok(text.to_owned())
}

fn check_actor(actor_kind: &str) -> TransitionOutcome<String> {
    let actor = actor_kind.trim();
    if ACTORS_OF_AUDIT.contains(&actor) {
        return Ok(actor.to_owned());
    }
    Err(StoreError::Domain(DomainError::Validation {
        field: "actor_kind",
        reason: format!(
            "use one of these actor kinds: {}",
            ACTORS_OF_AUDIT.join(", ")
        ),
    }))
}

fn revision_row(row: &Row<'_>) -> rusqlite::Result<FlowRevision> {
    Ok(FlowRevision {
        id: column_id(row, 0)?,
        org_id: column_id(row, 1)?,
        flow_id: column_id(row, 2)?,
        number: column_u64(row, 3)?,
        source: row.get(4)?,
        source_sha256: row.get(5)?,
        definition_json: row.get(6)?,
        schema_version: column_u32(row, 7)?,
        published_at: row.get(8)?,
        published_by: row.get(9)?,
        resolutions_json: row.get(10)?,
    })
}
