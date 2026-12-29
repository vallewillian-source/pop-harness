use poph_types::{DomainError, FlowId, OrgId, RevisionId};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};

use super::flow_documents::insert_documents;
use super::flows::{validate_name, validate_slug};
use super::{NewFlowRevisionDocument, column_id, column_u64, conflict_or_missing};
use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::model::{FlowPublication, NewFlowPublication, PublicationTarget};

const COLUMNS: &str = "id, org_id, actor_key, actor_kind, actor_id, operation_id, flow_id,
    revision_id, revision_number, source_sha256, request_digest, outcome, receipt_json, created_at";

pub struct FlowPublications<'a>(pub(crate) &'a Store);

pub struct PublicationOutcome {
    pub publication: FlowPublication,
    pub replayed: bool,
}

pub fn actor_key(actor_kind: &str, actor_id: Option<&str>) -> String {
    let id = actor_id.map(str::trim).filter(|id| !id.is_empty());
    match id {
        Some(id) => format!("{actor_kind}:{id}"),
        None => format!("{actor_kind}:"),
    }
}

impl FlowPublications<'_> {
    pub fn publish(
        &self,
        org: OrgId,
        max_flows_per_org: u64,
        new: NewFlowPublication,
    ) -> TransitionOutcome<PublicationOutcome> {
        self.publish_with_documents(org, max_flows_per_org, new, Vec::new())
    }

    pub fn publish_with_documents(
        &self,
        org: OrgId,
        max_flows_per_org: u64,
        new: NewFlowPublication,
        documents: Vec<NewFlowRevisionDocument>,
    ) -> TransitionOutcome<PublicationOutcome> {
        if new.source.trim().is_empty() {
            return Err(StoreError::Domain(DomainError::Validation {
                field: "source",
                reason: "the published text cannot be empty: it is the source the revision keeps"
                    .to_owned(),
            }));
        }
        if new.schema_version == 0 {
            return Err(StoreError::Domain(DomainError::Validation {
                field: "schema_version",
                reason: "the schema version starts at 1".to_owned(),
            }));
        }
        let now = self.0.now();
        let text_org = org.to_string();
        let key = actor_key(&new.actor_kind, new.actor_id.as_deref());
        self.0.write(move |conn| {
            write_publication(
                conn,
                &text_org,
                &key,
                max_flows_per_org,
                new,
                &documents,
                now,
            )
        })
    }

    pub fn get(
        &self,
        org: OrgId,
        actor_kind: &str,
        actor_id: Option<&str>,
        operation_id: &str,
    ) -> TransitionOutcome<Option<FlowPublication>> {
        let text_org = org.to_string();
        let key = actor_key(actor_kind, actor_id);
        let operation = operation_id.to_owned();
        self.0
            .read(move |conn| read_by_key(conn, &text_org, &key, &operation))
    }
}

fn write_publication(
    conn: &Connection,
    org: &str,
    key: &str,
    max_flows_per_org: u64,
    new: NewFlowPublication,
    documents: &[NewFlowRevisionDocument],
    now: i64,
) -> TransitionOutcome<PublicationOutcome> {
    let NewFlowPublication {
        operation_id,
        request_digest,
        source,
        source_sha256,
        definition_json,
        schema_version,
        resolutions_json,
        warnings_json,
        name,
        description,
        actor_kind,
        actor_id,
        target,
    } = new;
    if let Some(stored) = read_by_key(conn, org, key, &operation_id)? {
        if stored.request_digest != request_digest {
            return Err(StoreError::PublicationKeyReused { operation_id });
        }
        return Ok(PublicationOutcome {
            publication: stored,
            replayed: true,
        });
    }
    validate_name(&name)?;
    let (flow_id, outcome) = match target {
        PublicationTarget::Create { slug } => {
            validate_slug(&slug)?;
            let today: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM flows WHERE org_id = ?1",
                    params![org],
                    |row| row.get(0),
                )
                .map_err(StoreError::from)?;
            let current = today.max(0) as u64;
            if current >= max_flows_per_org {
                return Err(StoreError::FlowLimitPerOrg {
                    current,
                    cap: max_flows_per_org,
                });
            }
            let id = FlowId::generate();
            conn.execute(
                "INSERT INTO flows
                    (id, org_id, slug, name, description, status, draft_source, current_revision,
                     version)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'active', ?6, 1, 1)",
                params![id.to_string(), org, slug, name, description, source],
            )
            .map_err(|error| {
                StoreError::from_write_with(
                    "slug",
                    &[("name", "name"), ("description", "description")],
                    error,
                )
            })?;
            (id, "created")
        }
        PublicationTarget::Update { flow_id, expected } => {
            let text_flow = flow_id.to_string();
            let expected_i64 = i64::try_from(expected).unwrap_or(i64::MAX);
            let advanced = conn
                .execute(
                    "UPDATE flows
                        SET current_revision = COALESCE(current_revision, 0) + 1,
                            draft_source = ?4,
                            name = ?5,
                            description = ?6,
                            version = version + 1
                      WHERE org_id = ?1 AND id = ?2 AND version = ?3",
                    params![org, text_flow, expected_i64, source, name, description],
                )
                .map_err(|error| StoreError::from_write("draft_source", error))?;
            if advanced == 0 {
                return Err(conflict_or_missing(
                    conn, "flows", "flow", &text_flow, org, expected,
                ));
            }
            (flow_id, "updated")
        }
    };

    let text_flow = flow_id.to_string();
    let number: i64 = conn
        .query_row(
            "SELECT current_revision FROM flows WHERE org_id = ?1 AND id = ?2",
            params![org, text_flow],
            |row| row.get(0),
        )
        .map_err(StoreError::from)?;
    let revision_number = number.max(1) as u64;
    let revision_id = RevisionId::generate();
    let text_revision = revision_id.to_string();

    conn.execute(
        "INSERT INTO flow_revisions
            (id, org_id, flow_id, number, source, source_sha256, definition_json, schema_version,
             published_at, published_by, resolutions_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            text_revision,
            org,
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
    insert_documents(conn, org, &text_revision, documents, now)?;

    let detail = json!({
        "operation_id": operation_id,
        "outcome": outcome,
        "revision": revision_number,
        "revision_id": text_revision,
        "schema_version": schema_version,
        "source_sha256": source_sha256,
    });
    conn.execute(
        "INSERT INTO audit_log
            (id, org_id, actor_kind, actor_id, action, entity, entity_id, detail_json, created_at)
         VALUES (?1, ?2, ?3, ?4, 'flow_publish', 'flow', ?5, ?6, ?7)",
        params![
            poph_types::AuditId::generate().to_string(),
            org,
            actor_kind,
            actor_id,
            text_flow,
            detail.to_string(),
            now
        ],
    )
    .map_err(|error| {
        StoreError::from_write_with("actor_kind", &[("actor_kind", "actor_kind")], error)
    })?;

    let (slug, stored_name, stored_description, status, current_revision, version): (
        String,
        String,
        String,
        String,
        i64,
        i64,
    ) = conn
        .query_row(
            "SELECT slug, name, description, status, current_revision, version
               FROM flows WHERE org_id = ?1 AND id = ?2",
            params![org, text_flow],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )
        .map_err(StoreError::from)?;

    let receipt = json!({
        "operation_id": operation_id,
        "outcome": outcome,
        "flow": {
            "id": text_flow,
            "slug": slug,
            "name": stored_name,
            "description": stored_description,
            "status": status,
            "current_revision": current_revision.max(1),
            "version": version.max(1),
        },
        "revision": {
            "id": text_revision,
            "flow_id": text_flow,
            "number": revision_number,
            "schema_version": schema_version,
            "source_sha256": source_sha256,
            "published_at": now,
            "published_by": actor_kind,
            "resolutions": parse_json(&resolutions_json),
        },
        "digest": source_sha256,
        "actor": { "kind": actor_kind, "id": actor_id },
        "warnings": parse_json(&warnings_json),
        "created_at": now,
    })
    .to_string();

    let id = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO pop_flow_publications
            (id, org_id, actor_key, actor_kind, actor_id, operation_id, flow_id, revision_id,
             revision_number, source_sha256, request_digest, outcome, receipt_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            id,
            org,
            key,
            actor_kind,
            actor_id,
            operation_id,
            text_flow,
            text_revision,
            number,
            source_sha256,
            request_digest,
            outcome,
            receipt,
            now
        ],
    )
    .map_err(|error| StoreError::from_write("operation_id", error))?;

    let stored = read_by_key(conn, org, key, &operation_id)?.ok_or_else(|| {
        StoreError::Internal("the publication was written and did not come back on read".to_owned())
    })?;
    Ok(PublicationOutcome {
        publication: stored,
        replayed: false,
    })
}

fn parse_json(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or(Value::Null)
}

fn read_by_key(
    conn: &Connection,
    org: &str,
    key: &str,
    operation_id: &str,
) -> TransitionOutcome<Option<FlowPublication>> {
    conn.query_row(
        &format!(
            "SELECT {COLUMNS} FROM pop_flow_publications
              WHERE org_id = ?1 AND actor_key = ?2 AND operation_id = ?3"
        ),
        params![org, key, operation_id],
        row,
    )
    .optional()
    .map_err(StoreError::from)
}

fn row(row: &Row<'_>) -> rusqlite::Result<FlowPublication> {
    Ok(FlowPublication {
        id: row.get(0)?,
        org_id: column_id(row, 1)?,
        actor_key: row.get(2)?,
        actor_kind: row.get(3)?,
        actor_id: row.get(4)?,
        operation_id: row.get(5)?,
        flow_id: column_id(row, 6)?,
        revision_id: column_id(row, 7)?,
        revision_number: column_u64(row, 8)?,
        source_sha256: row.get(9)?,
        request_digest: row.get(10)?,
        outcome: row.get(11)?,
        receipt_json: row.get(12)?,
        created_at: row.get(13)?,
    })
}
