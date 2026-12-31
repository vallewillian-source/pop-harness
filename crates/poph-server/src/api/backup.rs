use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use poph_store::StoreError;
use poph_store::backup::{self, ImportReport, ImportTarget, ImportUpdates, OrgSnapshot};
use poph_store::backup_document::{self, BackupDocument};
use poph_types::{DomainError, OrgId};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

use super::audit;

pub const LIMIT_IMPORT_BYTES: u64 = 64 * 1024 * 1024;

pub const LIMIT_IMPORT: usize = LIMIT_IMPORT_BYTES as usize;

#[derive(Deserialize)]
pub struct OrgPath {
    org_id: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct ExportParameters {
    #[serde(default)]
    #[serde(rename = "with_conversations")]
    pub include_conversations: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct ImportParameters {
    #[serde(default)]
    #[serde(rename = "overwrite")]
    pub overwrite: Option<String>,
}

impl ImportParameters {
    fn overwrite(&self) -> Result<bool, ApiError> {
        match self.overwrite.as_deref() {
            None => Ok(false),
            Some(text) if text.eq_ignore_ascii_case("true") => Ok(true),
            Some(text) if text.eq_ignore_ascii_case("false") => Ok(false),
            Some(other) => Err(ApiError::validation(
                "overwrite",
                format!("`{other}` is not a boolean; use true or false"),
            )),
        }
    }
}

#[doc = " `GET …/backup`: returns the org snapshot file."]
#[utoipa::path(get, operation_id="backup_export", path="/admin/v1/orgs/{org_id}/backup", tag="backup", security(("bearer" = [])), params(("org_id" = String, Path), ("with_conversations" = Option<bool>, Query, description = "Includes conversations, messages, turns, both queues and the carts (default: `false`)")), responses((status = 200, description = "The org backup file (JSON in the `poph-backup-org` format, version 1), as an attachment. An integration secret goes out only with the mask and the field name; a blob path does not go out", body = Value, content_type = "application/json"), (status = 400, description = "invalid `with_conversations`", body = crate::error::ErrorResponse), (status = 401, description = "No token", body = crate::error::ErrorResponse), (status = 403, description = "Org of another token", body = crate::error::ErrorResponse), (status = 404, description = "Org not found", body = crate::error::ErrorResponse), (status = 409, description = "Library file without content on disk", body = crate::error::ErrorResponse)))]
pub async fn export(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<OrgPath>,
    Query(q): Query<ExportParameters>,
) -> Result<Response, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let include_conversations = match q.include_conversations.as_deref() {
        None => false,
        Some(text) if text.eq_ignore_ascii_case("true") => true,
        Some(text) if text.eq_ignore_ascii_case("false") => false,
        Some(other) => {
            return Err(ApiError::validation(
                "with_conversations",
                format!("`{other}` is not a boolean; use true or false"),
            ));
        }
    };
    e.store.orgs().get(org)?;

    let state = e.clone();
    let (bytes, name) =
        tokio::task::spawn_blocking(move || build_file(&state, org, include_conversations))
            .await
            .map_err(|_| ApiError::internal())??;

    let mut response = (StatusCode::OK, bytes).into_response();
    let header = response.headers_mut();
    header.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    header.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("attachment; filename=\"{name}\""))
            .unwrap_or_else(|_| HeaderValue::from_static("attachment")),
    );
    header.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    header.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    Ok(response)
}

fn build_file(
    e: &ServerState,
    org: OrgId,
    include_conversations: bool,
) -> Result<(Vec<u8>, String), ApiError> {
    let mut snapshot = e.store.org_snapshot(org, include_conversations)?;
    let personal_contacts_omitted = backup::omit_personal_contacts(&mut snapshot);
    let personal_conversations_omitted = backup::omit_personal_conversations(&mut snapshot);
    let blobs = read_blobs(e, &snapshot, org)?;
    let key = e.encryption_key.clone();
    let name_of_secret = move |blob: &[u8]| -> Option<Vec<String>> {
        let map = key.as_ref()?.decifrar(blob).ok()?;
        Some(map.keys().cloned().collect())
    };
    let document = backup_document::document(
        &snapshot,
        include_conversations,
        e.store.now(),
        &blobs,
        personal_contacts_omitted,
        personal_conversations_omitted,
        &name_of_secret,
    );
    let bytes = serde_json::to_vec(&document).map_err(|_| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "could not build the backup file",
        )
    })?;
    let slug = snapshot
        .org
        .get("slug")
        .and_then(Value::as_str)
        .unwrap_or("org");
    Ok((bytes, file_name(slug, e.store.now())))
}

fn read_blobs(
    e: &ServerState,
    snapshot: &OrgSnapshot,
    org: OrgId,
) -> Result<BTreeMap<String, Vec<u8>>, ApiError> {
    let mut names_by_sha = BTreeMap::new();
    for table in ["file_library", "attachments"] {
        for line in snapshot.tables.get(table).into_iter().flatten() {
            let (Some(sha), Some(name)) = (
                line.get("sha256").and_then(Value::as_str),
                line.get("name").and_then(Value::as_str),
            ) else {
                continue;
            };
            names_by_sha
                .entry(sha.to_owned())
                .or_insert_with(|| name.to_owned());
        }
    }
    let folder = &e.files.blob_folder;
    let limit = e.files.byte_limit;
    let mut blobs = BTreeMap::new();
    for (sha, name) in names_by_sha {
        let bytes = poph_files::blob::read(folder, org, &sha, limit).map_err(|error| {
            tracing::warn!(org = %org, sha = %sha, reason = %error, "export without the content of one file");
            ApiError::new(
                StatusCode::CONFLICT,
                "backup_incomplete",
                format!(
                    "the content of the library file `{name}` is not on disk: the export does not go out half done; restore the file and export again"
                ),
            )
            .with_details(json!({ "name": name }))
        })?;
        blobs.insert(sha, bytes);
    }
    Ok(blobs)
}

fn file_name(slug: &str, now_ms: i64) -> String {
    let slug: String = slug
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let slug = if slug.trim_matches('-').is_empty() {
        "org".to_owned()
    } else {
        slug
    };
    format!("{slug}-backup-{}.json", stamp(now_ms))
}

fn stamp(now_ms: i64) -> String {
    let second = now_ms.div_euclid(1000);
    let days = second.div_euclid(86_400);
    let in_day = second.rem_euclid(86_400);
    let (year, month, day) = civil_date(days);
    let hour = in_day / 3_600;
    let minute = (in_day % 3_600) / 60;
    format!("{year:04}{month:02}{day:02}-{hour:02}{minute:02}")
}

fn civil_date(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let adjusted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * adjusted_month + 2) / 5 + 1;
    let month = if adjusted_month < 10 {
        adjusted_month + 3
    } else {
        adjusted_month - 9
    };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month as u32, day as u32)
}

#[doc = " `POST …/backup/import`: rebuilds the org from the path out of the body file."]
#[utoipa::path(post, operation_id="backup_import", path="/admin/v1/orgs/{org_id}/backup/import", tag="backup", security(("bearer" = [])), params(("org_id" = String, Path), ("overwrite" = Option<bool>, Query, description = "Allows the import to update rows that already exist in the org (default: `false`, which refuses with `409 import_overwrites` and writes nothing)")), request_body(content = Value, content_type = "application/json", description = "File produced by `GET …/backup` (or `poph backup export`), up to 64 MB"), responses((status = 200, description = "Import report: rows inserted/updated per table, secrets to type again and the index", body = Value), (status = 400, description = "Corrupted file, unknown format or version, or `overwrite` that is not a boolean", body = crate::error::ErrorResponse), (status = 401, description = "No token", body = crate::error::ErrorResponse), (status = 403, description = "Org of another token", body = crate::error::ErrorResponse), (status = 404, description = "Destination org not found", body = crate::error::ErrorResponse), (status = 409, description = "`import_overwrites` (it would update existing rows without `overwrite=true`), natural key conflict or library file without content on disk; nothing was written", body = crate::error::ErrorResponse), (status = 413, description = "File above the limit", body = crate::error::ErrorResponse)))]
pub async fn import(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<OrgPath>,
    Query(q): Query<ImportParameters>,
    header: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let overwrite = q.overwrite()?;

    if let Some(size) = header
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|text| text.parse::<u64>().ok())
        && size > LIMIT_IMPORT_BYTES
    {
        return Err(file_large());
    }
    let bytes = match body {
        Ok(bytes) => bytes,
        Err(rejeicao) => {
            let response = rejeicao.into_response();
            return Err(if response.status() == StatusCode::PAYLOAD_TOO_LARGE {
                file_large()
            } else {
                ApiError::invalid("could not read the request body")
            });
        }
    };
    if bytes.len() as u64 > LIMIT_IMPORT_BYTES {
        return Err(file_large());
    }

    e.store.orgs().get(org)?;

    let document = tokio::task::spawn_blocking(move || backup_document::read_document(&bytes))
        .await
        .map_err(|_| ApiError::internal())?
        .map_err(file_refused)?;

    let BackupDocument {
        snapshot,
        blobs,
        with_conversations: include_conversations,
    } = document;
    let state = e.clone();
    let result = tokio::task::spawn_blocking(move || {
        let conflict = state
            .store
            .check_import_conflicts(&snapshot, ImportTarget::Existing(org))
            .map_err(check_error)?;
        if !conflict.is_empty() {
            return Ok(ImportOutcome::Conflict(conflict));
        }
        if !overwrite {
            let update = state
                .store
                .check_import_updates(&snapshot, ImportTarget::Existing(org))
                .map_err(check_error)?;
            if !update.empty() {
                return Ok(ImportOutcome::WouldOverwrite(update));
            }
        }
        write_in_target(&state, org, snapshot, &blobs, overwrite).map(|result| match result {
            Ok(report) => ImportOutcome::Imported(report),
            Err(update) => ImportOutcome::WouldOverwrite(update),
        })
    })
    .await
    .map_err(|_| ApiError::internal())??;
    let report = match result {
        ImportOutcome::Conflict(conflict) => return Err(conflict_of_import(&conflict)),
        ImportOutcome::WouldOverwrite(update) => {
            return Err(overwrites_import(&update));
        }
        ImportOutcome::Imported(report) => report,
    };

    audit::register(
        &e,
        &ident,
        Some(org),
        "backup_import",
        "org",
        org.to_string(),
    )?;

    let (index, warning) = reindex(&e, org).await;
    Ok(Json(json!({
        "org": {"id": report.org.to_string(), "created": report.created_org},
        "with_conversations": include_conversations,
        "tables": table_of_report(&report),
        "total": report.total(),
        "secrets_to_reenter": report.secrets_to_reenter,
        "index": index,
        "notice": warning,
    })))
}

enum ImportOutcome {
    Conflict(Vec<String>),
    WouldOverwrite(ImportUpdates),
    Imported(ImportReport),
}

fn file_large() -> ApiError {
    ApiError::new(
        StatusCode::PAYLOAD_TOO_LARGE,
        "payload_too_large",
        format!(
            "the file passes the {} MB per-request limit; export without the conversations (or with `with_conversations=false`) or import into an installation with the smaller file",
            LIMIT_IMPORT_BYTES / (1024 * 1024)
        ),
    )
}

fn file_refused(error: backup_document::DocumentError) -> ApiError {
    match &error {
        backup_document::DocumentError::Json(_) => ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_backup",
            format!("the body is not a POP Harness backup ({error})"),
        ),
        backup_document::DocumentError::Format(_) => {
            ApiError::new(StatusCode::BAD_REQUEST, "invalid_backup", error.to_string())
        }
        backup_document::DocumentError::Version {
            read: read_version,
            entendida: supported_version,
        } => ApiError::new(StatusCode::BAD_REQUEST, "invalid_backup", error.to_string())
            .with_details(
                json!({ "version": read_version, "supported_version": supported_version }),
            ),
    }
}

fn conflict_of_import(conflict: &[String]) -> ApiError {
    let shown: Vec<Value> = conflict
        .iter()
        .take(5)
        .cloned()
        .map(Value::String)
        .collect();
    let rest = conflict.len().saturating_sub(shown.len());
    let mut reason = format!(
        "the import was refused before writing: {}",
        conflict
            .iter()
            .take(5)
            .cloned()
            .collect::<Vec<_>>()
            .join("; ")
    );
    if rest > 0 {
        reason.push_str(&format!("; and {rest} more"));
    }
    reason.push_str(
        ". Nothing was written: rename one of the two sides or import into an instance without those resources",
    );
    ApiError::new(StatusCode::CONFLICT, "conflict", reason).with_details(json!({
        "conflicts": shown,
        "conflicts_more": rest,
    }))
}

fn overwrites_import(update: &ImportUpdates) -> ApiError {
    let example: Vec<Value> = update.examples.iter().cloned().map(Value::String).collect();
    let tables: Map<String, Value> = update
        .tables
        .iter()
        .map(|(table, rows)| (table.clone(), Value::from(*rows)))
        .collect();
    ApiError::new(
        StatusCode::CONFLICT,
        "import_overwrites",
        format!(
            "the import would update {} existing row(s) in this org; nothing was written. Repeat with `overwrite=true` to allow it",
            update.total
        ),
    )
    .with_details(json!({
        "tables": tables,
        "lines": update.total,
        "examples": example,
    }))
}

fn write_in_target(
    e: &ServerState,
    org: OrgId,
    snapshot: OrgSnapshot,
    blobs: &BTreeMap<String, Vec<u8>>,
    overwrite: bool,
) -> Result<Result<ImportReport, ImportUpdates>, ApiError> {
    let folder = &e.files.blob_folder;
    for (sha, content) in blobs {
        match poph_files::blob::write(folder, org, content) {
            Ok(stored) if stored.sha256 == *sha => {}
            Ok(_) => {
                return Err(ApiError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal",
                    "the content of a backup file was written with another sha256; nothing was imported",
                ));
            }
            Err(error) => {
                tracing::warn!(org = %org, reason = %error, "failed to write the import blob");
                return Err(ApiError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal",
                    "could not write the content of a backup file",
                ));
            }
        }
    }
    e.store
        .import_protected_snapshot(snapshot, ImportTarget::Existing(org), overwrite)
        .map_err(import_error)
}

fn check_error(error: StoreError) -> ApiError {
    match error {
        StoreError::Domain(DomainError::NotFound { entity, id }) => {
            ApiError::not_found(entity, &id)
        }
        other => ApiError::from(other),
    }
}

fn import_error(error: StoreError) -> ApiError {
    match error {
        StoreError::Domain(DomainError::Validation {
            field: "backup",
            reason,
        }) => ApiError::new(StatusCode::BAD_REQUEST, "invalid_backup", reason)
            .with_details(json!({ "field": "backup" })),
        other => ApiError::from(other),
    }
}

fn table_of_report(report: &ImportReport) -> Map<String, Value> {
    report
        .tables
        .iter()
        .map(|(name, stored)| {
            (
                name.clone(),
                json!({"inserted": stored.inserted, "updated": stored.updated}),
            )
        })
        .collect()
}

pub(crate) async fn reindex(e: &ServerState, org: OrgId) -> (Value, Option<String>) {
    use poph_rag::{Embedder, Index, IndexConfig, ModelConfig, OrtEmbedder};

    static SINCRONIZACAO: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = SINCRONIZACAO.lock().await;

    let pending = || {
        json!({
            "knowledge_base": {"agents": 0, "passages": 0},
            "products": {"passages": 0},
        })
    };
    let config = ModelConfig {
        directory: e.config.models(),
        ..ModelConfig::default()
    };
    let model = match tokio::task::spawn_blocking(move || OrtEmbedder::open_model(&config, None))
        .await
    {
        Ok(Ok(model)) => model,
        Ok(Err(error)) => {
            return (
                pending(),
                Some(format!(
                    "embedding model unavailable ({error}). The material was imported, but the index did not become ready: run `poph kb reindex` and `poph product reindex` when the model is available"
                )),
            );
        }
        Err(_) => {
            return (
                pending(),
                Some(
                    "could not open the embedding model. The material was imported, but the index did not become ready: run `poph kb reindex` and `poph product reindex`"
                        .to_owned(),
                ),
            );
        }
    };
    let embedder: Arc<dyn Embedder> = Arc::new(model);
    let mut notice: Vec<String> = Vec::new();

    let mut agents = 0usize;
    let mut passage = 0usize;
    match Index::open(
        e.store.rag_path(),
        Arc::clone(&embedder),
        IndexConfig::default(),
    ) {
        Ok((index, _)) => {
            let base = poph_agent::KnowledgeBase::new(Arc::clone(&e.store), Arc::new(index));
            match base.synchronise_org(org).await {
                Ok(reports) => {
                    agents = reports.len();
                    passage = reports
                        .iter()
                        .map(|(agent, report)| {
                            base.index()
                                .count_chunks(org, *agent)
                                .unwrap_or(report.stored_chunks)
                        })
                        .sum();
                }
                Err(error) => {
                    tracing::warn!(org = %org, reason = %error, "failed to reindex the knowledge base of the imported org");
                    notice.push(
                        "could not reindex the knowledge base; run `poph kb reindex`".to_owned(),
                    );
                }
            }
        }
        Err(error) => {
            tracing::warn!(org = %org, reason = %error, "failed to open the knowledge base index");
            notice
                .push("could not open the knowledge base index; run `poph kb reindex`".to_owned());
        }
    }

    let mut passage_product = 0usize;
    match Index::open(
        e.store.rag_path(),
        Arc::clone(&embedder),
        IndexConfig::default(),
    ) {
        Ok((index, _)) => {
            let catalog = poph_agent::ProductCatalog::new(Arc::clone(&e.store), Arc::new(index));
            match catalog.synchronise_org(org).await {
                Ok(reports) => {
                    passage_product = reports
                        .iter()
                        .map(|(agent, report)| {
                            catalog
                                .index()
                                .count_product_chunks(org, *agent)
                                .unwrap_or(report.stored_chunks)
                        })
                        .sum();
                }
                Err(error) => {
                    tracing::warn!(org = %org, reason = %error, "failed to reindex the products of the imported org");
                    notice.push(
                        "could not reindex the products; run `poph product reindex`".to_owned(),
                    );
                }
            }
        }
        Err(error) => {
            tracing::warn!(org = %org, reason = %error, "failed to open the product index");
            notice.push("could not open the product index; run `poph product reindex`".to_owned());
        }
    }

    (
        json!({
            "knowledge_base": {"agents": agents, "passages": passage},
            "products": {"passages": passage_product},
        }),
        if notice.is_empty() {
            None
        } else {
            Some(notice.join("; "))
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamp_uses_utc_civil_date() {
        assert_eq!(stamp(0), "19700101-0000");
        assert_eq!(stamp(1_700_000_000_000), "20231114-2213");
        assert_eq!(stamp(1_709_210_096_000), "20240229-1234");
        assert_eq!(civil_date(0), (1970, 1, 1));
    }

    #[test]
    fn file_name_uses_slug_and_stamp() {
        assert_eq!(
            file_name("org-source", 1_700_000_000_000),
            "org-source-backup-20231114-2213.json"
        );
        assert_eq!(
            file_name("org source!", 0),
            "org-source--backup-19700101-0000.json"
        );
        assert_eq!(file_name("", 0), "org-backup-19700101-0000.json");
    }
}
