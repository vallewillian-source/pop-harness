use crate::{
    auth::Identity,
    error::{ApiError, id_from_url as parse_path_id},
    state::ServerState,
};
use axum::{Json, extract::Path, extract::State, http::StatusCode};
use poph_types::OrgId;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
pub struct PathParams {
    org_id: String,
    kind: String,
}

#[derive(Deserialize)]
pub struct OrgPath {
    org_id: String,
}

#[utoipa::path(get,operation_id="manifests_list",path="/admin/v1/orgs/{org_id}/manifests",tag="manifests",params(("org_id"=String,Path)),security(("bearer"=[])),responses((status=200,description="Plugins declared in the instance configuration: one item per type (`kind`) with name, version and status (`ok`/`indisponivel`); a plugin that does not answer comes out marked and does not take the list down",body=Value)))]
pub async fn list(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<OrgPath>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let items = e.manifests.list().await;
    Ok(Json(json!({ "items": items })))
}

#[utoipa::path(operation_id = "manifests_show", get,path="/admin/v1/orgs/{org_id}/manifests/{kind}",tag="manifests",params(("org_id"=String,Path),("kind"=String,Path)),security(("bearer"=[])),responses((status=200,description="Plugin manifest (name, version, capabilities, limits and the JSON Schema of configuration and secrets)",body=Value),(status=404,description="Type without a declared plugin",body=crate::error::ErrorResponse),(status=503,description="Declared plugin that did not answer the handshake",body=crate::error::ErrorResponse)))]
pub async fn show(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<PathParams>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let kind = c.kind.trim();
    if kind.is_empty() {
        return Err(ApiError::validation("kind", "required"));
    }
    match e.manifests.manifest(kind).await {
        Ok(manifesto) => Ok(Json(
            serde_json::to_value(&manifesto).unwrap_or_else(|_| json!({ "kind": kind })),
        )),
        Err(failure @ crate::manifests::ManifestFailure::Undeclared) => Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "not_found",
            format!("manifest `{kind}` not found: {}", failure.message()),
        )
        .with_details(json!({ "kind": kind }))),
        Err(failure @ crate::manifests::ManifestFailure::Unavailable { .. }) => Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "manifest_unavailable",
            failure.message(),
        )
        .with_details(json!({ "kind": kind }))),
    }
}
