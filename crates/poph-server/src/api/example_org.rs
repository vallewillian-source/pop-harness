use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use poph_store::backup::{ImportTarget, OrgSnapshot};
use poph_store::backup_document;
use poph_store::{Org, StoreError};
use poph_types::OrgId;
use serde::Serialize;
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::auth::Identity;
use crate::error::ApiError;
use crate::state::ServerState;

use super::orgs::OrgJson;

pub const EXAMPLE_EXTERNAL_TENANT_ID: &str = "pop-harness-example-store";

const EXAMPLE_ASSET: &[u8] = include_bytes!("../../assets/example-org.json");

const AUDIT_ACTION: &str = "create_example";

const AUDIT_ENTITY: &str = "org";

const SUGGESTED_QUESTIONS: usize = 3;

const CONFLICT_SAMPLE: usize = 5;

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ExampleOrgJson)]
pub struct ExampleOrgJson {
    #[doc = " Organization that was created or that already existed, in the same shape as the org responses."]
    pub org: OrgJson,
    #[doc = " `true` when this call created the organization; `false` when it already existed and nothing was duplicated."]
    pub created: bool,
    #[doc = " The three suggested questions, in order: one answered by an article, one by a product and one that asks for a human handoff."]
    pub suggested_questions: Vec<String>,
    #[doc = " Index report after synchronizing the org: `knowledge_base` and `products` with agents and passage counts."]
    #[schema(value_type = Object)]
    pub index: Value,
    #[doc = " Warning when the embedding model is unavailable and the index did not become ready; `null` when the index is ready."]
    pub notice: Option<String>,
}

#[doc = " `POST /admin/v1/orgs/example` (global token only): creates the fictional example store through the same"]
#[doc = " import mechanism as the org backup, with the index ready when the embedding model is available. A repeated"]
#[doc = " call returns the existing example org (`200`) without duplicating anything; the creation answers `201`."]
#[utoipa::path(
    post,
    path = "/admin/v1/orgs/example",
    tag = "orgs",
    operation_id = "orgs_create_example",
    security(("bearer" = [])),
    responses(
        (status = 201, description = "Example organization created; the index is ready when the embedding model is installed", body = ExampleOrgJson),
        (status = 200, description = "Example organization already existed; nothing was created again", body = ExampleOrgJson),
        (status = 401, description = "No token", body = crate::error::ErrorResponse),
        (status = 403, description = "Org token does not create the example org", body = crate::error::ErrorResponse),
        (status = 409, description = "Another org already uses the example slug or one of the example ids", body = crate::error::ErrorResponse)
    )
)]
pub async fn create(
    State(state): State<ServerState>,
    identity: Identity,
) -> Result<(StatusCode, Json<ExampleOrgJson>), ApiError> {
    identity.require_global()?;
    let (snapshot, questions) = load_asset()?;
    if let Some(org) = existing_example(&state)? {
        return existing_response(&state, org, questions).await;
    }
    let snapshot = fresh_snapshot(snapshot, state.store.now())?;
    let conflicts = state
        .store
        .check_import_conflicts(&snapshot, ImportTarget::Origin)?;
    if !conflicts.is_empty() {
        return Err(conflicts_error(&conflicts));
    }
    let report = match state
        .store
        .import_protected_snapshot(snapshot, ImportTarget::Origin, false)
    {
        Ok(Ok(report)) => report,
        Ok(Err(_)) => {
            if let Some(org) = existing_example(&state)? {
                return existing_response(&state, org, questions).await;
            }
            return Err(ApiError::internal());
        }
        Err(error) => {
            if let Some(org) = existing_example(&state)? {
                return existing_response(&state, org, questions).await;
            }
            return Err(import_error(error));
        }
    };
    let org = state.store.orgs().get(report.org)?;
    super::audit::register(
        &state,
        &identity,
        Some(org.id),
        AUDIT_ACTION,
        AUDIT_ENTITY,
        org.id.to_string(),
    )?;
    let (index, notice) = super::backup::reindex(&state, org.id).await;
    Ok((
        StatusCode::CREATED,
        Json(ExampleOrgJson {
            org: org_json(&state, &org)?,
            created: true,
            suggested_questions: questions,
            index,
            notice,
        }),
    ))
}

fn load_asset() -> Result<(OrgSnapshot, Vec<String>), ApiError> {
    let document: Value =
        serde_json::from_slice(EXAMPLE_ASSET).map_err(|_| ApiError::internal())?;
    let parsed = backup_document::read_document(EXAMPLE_ASSET).map_err(|_| ApiError::internal())?;
    if !parsed.blobs.is_empty() {
        return Err(ApiError::internal());
    }
    let questions: Vec<String> = document
        .get("suggested_questions")
        .cloned()
        .ok_or_else(ApiError::internal)
        .and_then(|value| serde_json::from_value(value).map_err(|_| ApiError::internal()))?;
    if questions.len() != SUGGESTED_QUESTIONS || questions.iter().any(|text| text.trim().is_empty())
    {
        return Err(ApiError::internal());
    }
    Ok((parsed.snapshot, questions))
}

fn fresh_snapshot(mut snapshot: OrgSnapshot, now: i64) -> Result<OrgSnapshot, ApiError> {
    let fresh = OrgId::generate();
    let object = snapshot
        .org
        .as_object_mut()
        .ok_or_else(ApiError::internal)?;
    object.insert("id".to_owned(), Value::String(fresh.to_string()));
    object.insert("status".to_owned(), Value::String("active".to_owned()));
    object.insert("version".to_owned(), json!(1));
    object.insert("created_at".to_owned(), json!(now));
    object.insert("updated_at".to_owned(), json!(now));
    object.insert(
        "external_tenant_id".to_owned(),
        Value::String(EXAMPLE_EXTERNAL_TENANT_ID.to_owned()),
    );
    Ok(snapshot)
}

fn existing_example(state: &ServerState) -> Result<Option<Org>, ApiError> {
    Ok(state
        .store
        .orgs()
        .by_external_tenant(EXAMPLE_EXTERNAL_TENANT_ID)?)
}

async fn existing_response(
    state: &ServerState,
    org: Org,
    questions: Vec<String>,
) -> Result<(StatusCode, Json<ExampleOrgJson>), ApiError> {
    let (index, notice) = super::backup::reindex(state, org.id).await;
    Ok((
        StatusCode::OK,
        Json(ExampleOrgJson {
            org: org_json(state, &org)?,
            created: false,
            suggested_questions: questions,
            index,
            notice,
        }),
    ))
}

fn org_json(state: &ServerState, org: &Org) -> Result<OrgJson, ApiError> {
    let count = state.store.agents().count_active_by_org(&[org.id])?;
    Ok(OrgJson::of(org).with_active_agents(count.get(&org.id).copied().unwrap_or(0)))
}

fn conflicts_error(conflicts: &[String]) -> ApiError {
    let shown: Vec<Value> = conflicts
        .iter()
        .take(CONFLICT_SAMPLE)
        .cloned()
        .map(Value::String)
        .collect();
    let rest = conflicts.len().saturating_sub(shown.len());
    let mut reason = format!(
        "the example organization was refused before writing: {}",
        conflicts
            .iter()
            .take(CONFLICT_SAMPLE)
            .cloned()
            .collect::<Vec<_>>()
            .join("; ")
    );
    if rest > 0 {
        reason.push_str(&format!("; and {rest} more"));
    }
    reason.push_str(". Nothing was written");
    ApiError::new(StatusCode::CONFLICT, "conflict", reason).with_details(json!({
        "conflicts": shown,
        "conflicts_more": rest,
    }))
}

fn import_error(error: StoreError) -> ApiError {
    match error {
        StoreError::Domain(poph_types::DomainError::Validation {
            field: "backup",
            reason,
        }) => ApiError::conflict(reason),
        other => ApiError::from(other),
    }
}
