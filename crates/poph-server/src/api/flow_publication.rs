use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
};
use poph_store::{NewAuditEntry, Status};
use poph_types::{FlowId, OrgId};
use serde::Deserialize;
use serde_json::{Value, json};
use utoipa::ToSchema;

use super::{if_match_version, orgs::OrgPath};
use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::flow_service::{Actor, AuthoredRequest, FlowOperations};
use crate::state::ServerState;

#[derive(Deserialize)]
pub struct PublicationPath {
    org_id: String,
    operation_id: String,
}

#[derive(Deserialize)]
pub struct StatusPath {
    org_id: String,
    flow_id: String,
}

#[doc = " Body of `POST /flow-publications`: the stable operation key, the reviewed source with its digest, and either the existing flow or the explicit creation intent."]
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = FlowPublicationSubmission)]
pub struct Submission {
    #[doc = " Stable operation UUID chosen by the author. A replay with the same key and input returns the stored receipt."]
    operation_id: String,
    #[doc = " SHA-256 of the reviewed source, 64 hexadecimal characters."]
    digest: String,
    #[doc = " Reviewed script text, byte for byte."]
    source: String,
    #[doc = " `true` creates the flow from the script; an update sends `flow_id` instead."]
    #[serde(default)]
    create: bool,
    #[doc = " Unique script slug required by creation; it must equal the `id` of the script."]
    #[serde(default)]
    slug: Option<String>,
    #[doc = " Existing flow UUID that receives the new revision."]
    #[serde(default)]
    flow_id: Option<String>,
}

#[doc = " Body of `PATCH /flow-publications/status/{flow_id}`: the activation status only."]
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = FlowPublicationStatus)]
pub struct StatusData {
    #[doc = " `active` or `inactive`."]
    status: String,
}

fn operation_key(text: &str) -> Result<String, ApiError> {
    let parsed = uuid::Uuid::parse_str(text.trim()).map_err(|error| {
        ApiError::validation(
            "operation_id",
            format!("use a stable UUID for the operation key: {error}"),
        )
    })?;
    Ok(parsed.to_string())
}

fn actor(identity: &Identity) -> Actor {
    Actor {
        kind: super::audit::actor_kind(identity).to_owned(),
        id: Some(identity.actor_id()),
    }
}

fn reviewed_digest(text: &str) -> Result<String, ApiError> {
    let clean = text.trim().to_ascii_lowercase();
    let valid = clean.len() == 64 && clean.chars().all(|character| character.is_ascii_hexdigit());
    if valid {
        Ok(clean)
    } else {
        Err(ApiError::validation(
            "digest",
            "use the SHA-256 of the reviewed source as 64 hexadecimal characters",
        ))
    }
}

fn receipt_body(published: &poph_store::FlowPublication) -> Result<Value, ApiError> {
    serde_json::from_str(&published.receipt_json).map_err(|error| {
        tracing::error!(
            error = %error,
            operation_id = %published.operation_id,
            "the stored publication receipt is not readable JSON"
        );
        ApiError::internal()
    })
}

#[doc = " `POST /flow-publications`: publishes the reviewed source as a new revision, creating the flow when `create` is set. The receipt, the revision, the catalogue metadata and the audit are committed once, in one transaction."]
#[utoipa::path(
    post,
    path = "/admin/v1/orgs/{org_id}/flow-publications",
    tag = "flows",
    operation_id = "flow_publications_publish",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
        ("If-Match" = Option<String>, Header, description = "Current version of the flow; required when `flow_id` is sent"),
    ),
    request_body = Submission,
    responses(
        (status = 201, description = "New revision published: the stable receipt carries the outcome, the flow, the immutable revision, the digest, the actor and the warnings", body = Value),
        (status = 200, description = "Exact replay of an operation that already published: the stored receipt comes back and nothing is written again", body = Value),
        (status = 400, description = "Invalid body, unknown field, malformed operation key or digest, or an invalid creation intent", body = crate::error::ErrorResponse),
        (status = 403, description = "Org of another token", body = crate::error::ErrorResponse),
        (status = 404, description = "Flow does not exist or belongs to another org", body = crate::error::ErrorResponse),
        (status = 409, description = "The reviewed source changes the flow slug, the operation key was reused with a different input (`publication_key_reused`), or the digest does not match the source (`digest_mismatch`); nothing is written", body = crate::error::ErrorResponse),
        (status = 412, description = "Flow version differs from the current one; nothing is written", body = crate::error::ErrorResponse),
        (status = 422, description = "Script does not pass validation (`invalid_flow`), with the list of diagnostics; nothing is written", body = crate::error::ErrorResponse),
        (status = 428, description = "Missing `If-Match` on an update", body = crate::error::ErrorResponse),
    )
)]
pub async fn publish(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
    headers: HeaderMap,
    body: Result<Json<Submission>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_org(org)?;
    let Json(data) = body.map_err(|_| {
        ApiError::invalid(
            "invalid JSON body: use {\"operation_id\": \"<uuid>\", \"digest\": \"<sha256>\", \"source\": \"<flow script>\", \"create\": false, \"flow_id\": \"<uuid>\"}",
        )
    })?;
    if data.create && data.flow_id.is_some() {
        return Err(ApiError::invalid(
            "send either `create: true` or `flow_id`, not both: creation is explicit",
        ));
    }
    let flow_id = match data.flow_id.as_deref() {
        Some(text) => Some(parse_path_id::<FlowId>(text.trim())?),
        None if data.create => None,
        None => {
            return Err(ApiError::validation(
                "flow_id",
                "send the existing flow UUID to publish a new revision, or `create: true` to create the flow",
            ));
        }
    };
    let expected = if data.create {
        None
    } else {
        Some(if_match_version(&headers, "flow")?)
    };
    let slug = data.slug.as_deref().map(str::trim);
    if data.create && slug.is_none_or(str::is_empty) {
        return Err(ApiError::validation(
            "slug",
            "creation requires the unique slug of the script",
        ));
    }
    let request = AuthoredRequest {
        operation_id: operation_key(&data.operation_id)?,
        digest: reviewed_digest(&data.digest)?,
        source: data.source,
        create: data.create,
        slug: slug.filter(|slug| !slug.is_empty()).map(str::to_owned),
        flow_id,
        expected,
    };
    let operations = FlowOperations::new(&state.store, &state.flow_cache, &state.config);
    let published = operations.publish_authored(org, request, &actor(&identity))?;
    let receipt = receipt_body(&published.publication)?;
    let status = if published.replayed {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Ok((status, Json(receipt)))
}

#[doc = " `GET /flow-publications/{operation_id}`: the stored receipt of one operation of this actor in this org. A replay answers the same receipt byte for byte."]
#[utoipa::path(
    get,
    path = "/admin/v1/orgs/{org_id}/flow-publications/{operation_id}",
    tag = "flows",
    operation_id = "flow_publications_receipt",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
        ("operation_id" = String, Path, description = "Stable operation UUID sent on publication"),
    ),
    responses(
        (status = 200, description = "Stored receipt: outcome, flow, revision, digest, actor and warnings", body = Value),
        (status = 400, description = "Operation key that is not a UUID", body = crate::error::ErrorResponse),
        (status = 403, description = "Org of another token", body = crate::error::ErrorResponse),
        (status = 404, description = "No publication of this actor in this org carries that operation key", body = crate::error::ErrorResponse),
    )
)]
pub async fn receipt(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<PublicationPath>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_org(org)?;
    let operation = operation_key(&path.operation_id)?;
    let actor = actor(&identity);
    let stored =
        state
            .store
            .flow_publications()
            .get(org, &actor.kind, actor.id.as_deref(), &operation)?;
    let Some(found) = stored else {
        return Err(ApiError::not_found("flow publication", &operation));
    };
    Ok(Json(receipt_body(&found)?))
}

#[doc = " `PATCH /flow-publications/status/{flow_id}`: switches the flow between `active` and `inactive` and nothing else."]
#[utoipa::path(
    patch,
    path = "/admin/v1/orgs/{org_id}/flow-publications/status/{flow_id}",
    tag = "flows",
    operation_id = "flow_publications_status",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
        ("flow_id" = String, Path),
        ("If-Match" = String, Header, description = "Current version of the flow, as read before"),
    ),
    request_body = StatusData,
    responses(
        (status = 200, description = "Status changed: `flow_id`, `status` and the new flow `version`", body = Value),
        (status = 400, description = "Invalid body or a status other than `active` and `inactive`", body = crate::error::ErrorResponse),
        (status = 403, description = "Org of another token", body = crate::error::ErrorResponse),
        (status = 404, description = "Flow does not exist or belongs to another org", body = crate::error::ErrorResponse),
        (status = 412, description = "Flow version differs from the current one; nothing is written", body = crate::error::ErrorResponse),
        (status = 428, description = "Missing `If-Match`", body = crate::error::ErrorResponse),
    )
)]
pub async fn status(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<StatusPath>,
    headers: HeaderMap,
    body: Result<Json<StatusData>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_org(org)?;
    let flow_id = parse_path_id::<FlowId>(&path.flow_id)?;
    let version = if_match_version(&headers, "flow")?;
    let Json(data) =
        body.map_err(|_| ApiError::invalid("invalid JSON body: use {\"status\": \"active\"}"))?;
    let status = match data.status.trim() {
        "active" => Status::Active,
        "inactive" => Status::Inactive,
        other => {
            return Err(ApiError::validation(
                "status",
                format!("`{other}` is not a status; use active or inactive"),
            ));
        }
    };
    let flow = state.store.flows().update_status_audited(
        org,
        flow_id,
        version,
        status,
        NewAuditEntry {
            actor_kind: actor(&identity).kind,
            actor_id: Some(identity.actor_id()),
            action: "flow_update".to_owned(),
            entity: "flow".to_owned(),
            entity_id: Some(flow_id.to_string()),
            detail_json: json!({ "status": status.as_text() }).to_string(),
        },
    )?;
    Ok(Json(json!({
        "flow_id": flow_id.to_string(),
        "status": flow.status.as_text(),
        "version": flow.version,
    })))
}
