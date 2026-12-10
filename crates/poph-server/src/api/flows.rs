use axum::{
    Json,
    extract::{Path, Query, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
};
use poph_flows::Diagnostic;
use poph_store::{FlowChange, FlowFilter};
use poph_types::{FlowId, OrgId};
use serde::Deserialize;
use serde_json::{Value, json};
use utoipa::ToSchema;

use super::{ListJson, PageQuery, if_match_version, next_cursor, request_status};
use crate::{
    auth::Identity,
    error::{ApiError, id_from_url as parse_path_id},
    flow_service::{
        Actor, FlowError, FlowOperations, comparison_json, flow_json, flow_with_draft_json,
        full_revision_json, preview_json, revision_summary_json, validation_json,
    },
    state::ServerState,
};

const LIMIT_DEFAULT_REVISION: u32 = 50;
const LIMIT_MAXIMUM: u32 = 200;

#[derive(Deserialize)]
pub struct OrgPath {
    org_id: String,
}

#[derive(Deserialize)]
pub struct FlowPath {
    org_id: String,
    flow_id: String,
}

#[derive(Deserialize)]
pub struct RevisionPath {
    org_id: String,
    flow_id: String,
    number: String,
}

#[doc = " Body with a script: `validate` and `format`."]
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = ScriptData)]
pub struct ScriptData {
    #[doc = " Flow script text."]
    source: String,
}

#[doc = " Body of `POST /flows`: the script and whether revision 1 goes out with it."]
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = CreationData)]
pub struct CreationData {
    #[doc = " Script text. The flow `id`, `name` and `description` come from it."]
    source: String,
    #[doc = " Publish revision 1 in the same call. Default: `false` (only the draft)."]
    #[serde(default)]
    publish: bool,
}

#[doc = " Body of `POST /flows/{flow_id}/publish`. Absent, it publishes the draft."]
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = PublicationData)]
pub struct PublicationData {
    #[doc = " Text to publish instead of the stored draft."]
    source: Option<String>,
}

#[doc = " Body of `PATCH /flows/{flow_id}`: only what came changes."]
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = PatchData)]
pub struct PatchData {
    #[doc = " New name (it does not change the script `id`)."]
    name: Option<String>,
    #[doc = " New description."]
    description: Option<String>,
    #[doc = " New status: `active` or `inactive`."]
    status: Option<String>,
    #[doc = " New draft text (it may be invalid; publishing is what requires a good script)."]
    source: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct FlowsQuery {
    limit: Option<u32>,
    cursor: Option<String>,
    status: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct RevisionsQuery {
    limit: Option<u32>,
    cursor: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct DiffQuery {
    #[serde(rename = "from")]
    from: Option<String>,
    #[serde(rename = "to")]
    to: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct PreviewQuery {
    #[serde(rename = "step")]
    step: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct ExclusionQuery {
    force: Option<String>,
}

fn flow_refusal(diagnostic: &[Diagnostic]) -> ApiError {
    let errors = diagnostic.iter().filter(|d| d.is_error()).count();
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid_flow",
        format!(
            "the script does not pass validation: {errors} error(s) to fix; nothing was written"
        ),
    )
    .with_details(json!({ "diagnostics": diagnostic }))
}

impl From<FlowError> for ApiError {
    fn from(failure: FlowError) -> Self {
        match failure {
            FlowError::StaleVersion {
                id,
                expected: expected_version,
                current: current_version,
            } => ApiError::version_conflict("flow", &id, expected_version, current_version),
            FlowError::EmptyScript => {
                ApiError::validation("source", "the script is empty: there is nothing to publish")
            }
            FlowError::InvalidScript(diagnostic) => flow_refusal(&diagnostic),
            FlowError::DigestMismatch { expected, found } => ApiError::new(
                StatusCode::CONFLICT,
                "digest_mismatch",
                "the reviewed digest does not match the sent source: nothing was written",
            )
            .with_details(json!({ "reviewed": expected, "sent": found })),
            FlowError::SlugMismatch { declared, script } => ApiError::validation(
                "slug",
                format!("the declared slug `{declared}` does not match the `id` of the script (`{script}`)"),
            ),
            FlowError::SlugChanged {
                flow_id,
                expected,
                found,
            } => ApiError::new(
                StatusCode::CONFLICT,
                "flow_slug_changed",
                "the reviewed source changes the slug of the flow: nothing was written",
            )
            .with_details(json!({ "flow_id": flow_id, "expected": expected, "found": found })),
            FlowError::PublicationKeyReused { operation_id } => ApiError::new(
                StatusCode::CONFLICT,
                "publication_key_reused",
                "the operation key was already used with a different reviewed input: nothing was written",
            )
            .with_details(json!({ "operation_id": operation_id })),
            FlowError::MissingRevision => ApiError::new(
                StatusCode::CONFLICT,
                "flow_not_published",
                "the flow has no published revision yet: publish the draft first",
            ),
            FlowError::DivergentIr(code) => ApiError::new(
                StatusCode::CONFLICT,
                code,
                "the published revision does not match the stored text: the read fails closed",
            ),
            FlowError::Internal => ApiError::internal(),
            FlowError::FlowLimit {
                current: count,
                cap: limit,
            } => ApiError::new(
                StatusCode::CONFLICT,
                "max_flows_per_org",
                format!("the organization already has {count} flows and the cap is {limit}"),
            )
            .with_details(json!({ "flows": count, "limit": limit })),
            FlowError::Database(error) => ApiError::from(error),
        }
    }
}

#[doc = " `POST /flows/validate`: compiles the script and returns the IR, the diagnostics and the resolutions. It writes nothing."]
#[utoipa::path(
    post,
    path = "/admin/v1/orgs/{org_id}/flows/validate",
    tag = "flows",
    operation_id = "flows_validate",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
    ),
    request_body = ScriptData,
    responses(
        (status = 200, description = "Compiles the script and returns `valid`, the IR, the diagnostics (with line and column) and the department resolutions; it writes nothing", body = Value),
        (status = 400, description = "Body without `source`", body = crate::error::ErrorResponse),
    )
)]
pub async fn validate_script(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<OrgPath>,
    body: Result<Json<ScriptData>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let Json(d) = body
        .map_err(|_| ApiError::invalid("invalid JSON body: use {\"source\": \"<flow script>\"}"))?;
    if d.source.trim().is_empty() {
        return Err(ApiError::validation(
            "source",
            "send the script text in `source`",
        ));
    }
    let ops = FlowOperations::new(&e.store, &e.flow_cache, &e.config);
    let validation = ops.validate(Some(org), &d.source)?;
    Ok(Json(validation_json(&validation)))
}

#[doc = " `GET /flows`: org list, with status filter and cursor."]
#[utoipa::path(
    get,
    path = "/admin/v1/orgs/{org_id}/flows",
    tag = "flows",
    operation_id = "flows_list",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
        ("status" = Option<String>, Query, description = "`active` or `inactive`"),
        ("limit" = Option<u32>, Query, description = "From 1 to 200; default 50"),
        ("cursor" = Option<String>, Query, description = "`next_cursor` of the previous page"),
    ),
    responses(
        (status = 200, description = "Org flows: `items` and `next_cursor`", body = ListJson<Value>),
        (status = 400, description = "invalid `status` or `cursor`", body = crate::error::ErrorResponse),
    )
)]
pub async fn list(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<OrgPath>,
    Query(q): Query<FlowsQuery>,
) -> Result<Json<ListJson<Value>>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let status = match q.status.as_deref() {
        None | Some("") => None,
        Some(text) => Some(request_status(text)?),
    };
    let page = PageQuery {
        limit: q.limit,
        cursor: q.cursor,
    }
    .page()?;
    let limit = page.limit;
    let flows = e.store.flows().list(org, &FlowFilter { status }, page)?;
    let items: Vec<Value> = flows.iter().map(flow_json).collect();
    let next_cursor = next_cursor(&flows, limit, |f| f.id.to_string());
    Ok(Json(ListJson { items, next_cursor }))
}

#[doc = " `POST /flows`: creates the flow from the script; `publish: true` publishes revision 1 with it."]
#[utoipa::path(
    post,
    path = "/admin/v1/orgs/{org_id}/flows",
    tag = "flows",
    operation_id = "flows_create",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
    ),
    request_body = CreationData,
    responses(
        (status = 201, description = "Flow created with the draft; with `publish: true`, revision 1 goes out with it", body = Value),
        (status = 409, description = "Org flow cap reached (`max_flows_per_org`), with `details.flows` and `details.limit`", body = crate::error::ErrorResponse),
        (status = 422, description = "Script does not pass validation (`invalid_flow`), with the list of diagnostics; nothing is written", body = crate::error::ErrorResponse),
    )
)]
pub async fn create(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<OrgPath>,
    body: Result<Json<CreationData>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let Json(d) = body.map_err(|_| {
        ApiError::invalid(
            "invalid JSON body: use {\"source\": \"<flow script>\", \"publish\": false}",
        )
    })?;
    if d.source.trim().is_empty() {
        return Err(ApiError::validation(
            "source",
            "send the script text in `source`",
        ));
    }
    let ops = FlowOperations::new(&e.store, &e.flow_cache, &e.config);
    let creation = ops.create(org, &d.source, d.publish, &Actor::token(ident.actor_id()))?;
    let mut body = flow_with_draft_json(&creation.flow);
    match creation.publication {
        Some(done) => {
            body["current_revision"] = json!(done.revision.number);
            body["revision"] = revision_summary_json(&done.revision);
            body["warnings"] = json!(done.warnings);
            body["version"] = json!(done.flow_version);
        }
        None => body["revision"] = Value::Null,
    }
    Ok((StatusCode::CREATED, Json(body)))
}

#[doc = " `GET /flows/{flow_id}`: detail with the revision that applies today."]
#[utoipa::path(
    get,
    path = "/admin/v1/orgs/{org_id}/flows/{flow_id}",
    tag = "flows",
    operation_id = "flows_show",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
        ("flow_id" = String, Path),
    ),
    responses(
        (status = 200, description = "Flow with the draft and the revision that applies today (`null` if it never published)", body = Value),
        (status = 404, description = "Flow does not exist or belongs to another org", body = crate::error::ErrorResponse),
    )
)]
pub async fn show(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<FlowPath>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let flow = e
        .store
        .flows()
        .get(org, parse_path_id::<FlowId>(&c.flow_id)?)?;
    let current = e.store.revisions().current(org, flow.id)?;
    let mut body = flow_with_draft_json(&flow);
    body["revision"] = current.as_ref().map_or(Value::Null, revision_summary_json);
    Ok(Json(body))
}

#[doc = " `PATCH /flows/{flow_id}`: name, description, status and draft, with `If-Match`."]
#[utoipa::path(
    patch,
    path = "/admin/v1/orgs/{org_id}/flows/{flow_id}",
    tag = "flows",
    operation_id = "flows_update",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
        ("flow_id" = String, Path),
        ("If-Match" = String, Header, description = "Current version of the Case or of the execution, as read before"),
    ),
    request_body = PatchData,
    responses(
        (status = 200, description = "Flow changed (only the sent fields change)", body = Value),
        (status = 400, description = "Invalid body or `status`", body = crate::error::ErrorResponse),
        (status = 404, description = "Flow does not exist or belongs to another org", body = crate::error::ErrorResponse),
        (status = 412, description = "Flow version differs from the current one", body = crate::error::ErrorResponse),
        (status = 428, description = "Missing `If-Match`", body = crate::error::ErrorResponse),
    )
)]
pub async fn update(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<FlowPath>,
    h: HeaderMap,
    body: Result<Json<PatchData>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<FlowId>(&c.flow_id)?;
    let version = if_match_version(&h, "flow")?;
    let Json(d) = body.map_err(|_| {
        ApiError::invalid(
            "invalid JSON body: use {\"name\", \"description\", \"status\", \"source\"}",
        )
    })?;
    let status = match d.status.as_deref() {
        None => None,
        Some(text) => Some(request_status(text)?),
    };
    let flow = e.store.flows().update(
        org,
        id,
        version,
        FlowChange {
            name: d.name,
            description: d.description,
            status,
            draft_source: d.source,
        },
    )?;
    super::audit::register(&e, &ident, Some(org), "flow_update", "flow", id.to_string())?;
    Ok(Json(flow_with_draft_json(&flow)))
}

#[doc = " `DELETE /flows/{flow_id}?force=`: deletes the flow; with an active execution, only with `force=true`."]
#[utoipa::path(
    delete,
    path = "/admin/v1/orgs/{org_id}/flows/{flow_id}",
    tag = "flows",
    operation_id = "flows_delete",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
        ("flow_id" = String, Path),
        ("force" = Option<String>, Query, description = "`true` abandons the active executions and deletes; default `false`"),
    ),
    responses(
        (status = 200, description = "Flow deleted: `id`, `deleted` and `abandoned_runs`", body = Value),
        (status = 400, description = "`force` that is neither `true` nor `false`", body = crate::error::ErrorResponse),
        (status = 404, description = "Flow does not exist or belongs to another org", body = crate::error::ErrorResponse),
        (status = 409, description = "There is an active execution and `force` did not come; `details.active_runs` carries the count, nothing is deleted", body = crate::error::ErrorResponse),
    )
)]
pub async fn delete(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<FlowPath>,
    Query(q): Query<ExclusionQuery>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<FlowId>(&c.flow_id)?;
    let force = match q.force.as_deref() {
        None | Some("") | Some("false") => false,
        Some("true") => true,
        Some(other) => {
            return Err(
                ApiError::invalid(format!("`force` is true or false, and `{other}` came"))
                    .with_details(json!({ "field": "force", "value": other })),
            );
        }
    };
    e.store.flows().get(org, id)?;
    let active: u64 = e
        .store
        .executions()
        .active_by_revision(org, id)?
        .iter()
        .map(|(_, count)| *count)
        .sum();
    if active > 0 && !force {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "conflict",
            format!(
                "the flow has {active} active interaction execution(s); send `force=true` to abandon them and delete"
            ),
        )
        .with_details(json!({ "active_runs": active })));
    }
    let abandoned = e.store.flows().delete(org, id, force)?;
    super::audit::register(&e, &ident, Some(org), "flow_delete", "flow", id.to_string())?;
    Ok(Json(json!({
        "id": id.to_string(),
        "deleted": true,
        "abandoned_runs": abandoned,
    })))
}

#[doc = " `POST /flows/{flow_id}/publish`: publishes the draft (or the body text) as a new revision."]
#[utoipa::path(
    post,
    path = "/admin/v1/orgs/{org_id}/flows/{flow_id}/publish",
    tag = "flows",
    operation_id = "flows_publish",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
        ("flow_id" = String, Path),
        ("If-Match" = String, Header, description = "Current version of the Case or of the execution, as read before"),
    ),
    request_body = Option<PublicationData>,
    responses(
        (status = 201, description = "New revision published: `revision`, flow `version` and `warnings`", body = Value),
        (status = 400, description = "`source` is blank", body = crate::error::ErrorResponse),
        (status = 404, description = "Flow does not exist or belongs to another org", body = crate::error::ErrorResponse),
        (status = 412, description = "Flow version differs from the current one; nothing is written", body = crate::error::ErrorResponse),
        (status = 422, description = "Script does not pass validation (`invalid_flow`), with the list of diagnostics; nothing is written", body = crate::error::ErrorResponse),
        (status = 428, description = "Missing `If-Match`", body = crate::error::ErrorResponse),
    )
)]
pub async fn publish(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<FlowPath>,
    h: HeaderMap,
    body: Result<Json<PublicationData>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<FlowId>(&c.flow_id)?;
    let version = if_match_version(&h, "flow")?;
    let data = match body {
        Ok(Json(d)) => d,
        Err(_) => PublicationData::default(),
    };
    let flow = e.store.flows().get(org, id)?;
    let source = data.source.unwrap_or_else(|| flow.draft_source.clone());
    let ops = FlowOperations::new(&e.store, &e.flow_cache, &e.config);
    let done = ops.publish(
        org,
        &flow,
        version,
        &source,
        &Actor::token(ident.actor_id()),
    )?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "revision": revision_summary_json(&done.revision),
            "version": done.flow_version,
            "warnings": done.warnings,
        })),
    ))
}

#[doc = " `GET /flows/{flow_id}/revisions`: revisions in number order, with a cursor by number."]
#[utoipa::path(
    get,
    path = "/admin/v1/orgs/{org_id}/flows/{flow_id}/revisions",
    tag = "flows",
    operation_id = "flows_list_revisions",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
        ("flow_id" = String, Path),
        ("limit" = Option<u32>, Query, description = "From 1 to 200; default 50"),
        ("cursor" = Option<String>, Query, description = "Number of the last revision of the previous page"),
    ),
    responses(
        (status = 200, description = "Revisions in number order: `items` and `next_cursor`", body = ListJson<Value>),
        (status = 400, description = "invalid `cursor`", body = crate::error::ErrorResponse),
        (status = 404, description = "Flow does not exist or belongs to another org", body = crate::error::ErrorResponse),
    )
)]
pub async fn list_revisions(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<FlowPath>,
    Query(q): Query<RevisionsQuery>,
) -> Result<Json<ListJson<Value>>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<FlowId>(&c.flow_id)?;
    let limit = q
        .limit
        .unwrap_or(LIMIT_DEFAULT_REVISION)
        .clamp(1, LIMIT_MAXIMUM);
    let after = match q.cursor.as_deref() {
        None | Some("") => None,
        Some(text) => Some(text.parse::<u64>().map_err(|_| {
            ApiError::invalid("invalid cursor: use the `next_cursor` of the previous page")
                .with_details(json!({ "field": "cursor", "value": text }))
        })?),
    };
    let revision = e.store.revisions().list(org, id, after, limit)?;
    let next_cursor = if revision.len() < limit as usize {
        None
    } else {
        revision.last().map(|r| r.number.to_string())
    };
    let items: Vec<Value> = revision.iter().map(revision_summary_json).collect();
    Ok(Json(ListJson { items, next_cursor }))
}

#[doc = " `GET /flows/{flow_id}/revisions/{number}`: one revision, with the text and the IR."]
#[utoipa::path(
    get,
    path = "/admin/v1/orgs/{org_id}/flows/{flow_id}/revisions/{number}",
    tag = "flows",
    operation_id = "flows_show_revision",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
        ("flow_id" = String, Path),
        ("number" = String, Path, description = "Revision number"),
    ),
    responses(
        (status = 200, description = "Revision with the published text, the IR, the hash and the resolutions", body = Value),
        (status = 400, description = "Number that is not a revision number", body = crate::error::ErrorResponse),
        (status = 404, description = "Revision does not exist or flow belongs to another org", body = crate::error::ErrorResponse),
    )
)]
pub async fn show_revision(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<RevisionPath>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<FlowId>(&c.flow_id)?;
    let number = c.number.parse::<u64>().map_err(|_| {
        ApiError::invalid(format!("`{}` is not a revision number", c.number))
            .with_details(json!({ "field": "revision", "value": c.number }))
    })?;
    let revision = e.store.revisions().get(org, id, number)?;
    Ok(Json(full_revision_json(&revision)))
}

#[doc = " `GET /flows/{flow_id}/diff?from=&to=`: what changed, and the interactions in each"]
#[doc = " revision."]
#[doc = ""]
#[doc = " The count is of **active** executions per revision (FX-20): it tells whether publishing now leaves"]
#[doc = " someone in the middle of an interaction on the old version."]
#[utoipa::path(
    get,
    path = "/admin/v1/orgs/{org_id}/flows/{flow_id}/diff",
    tag = "flows",
    operation_id = "flows_diff",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
        ("flow_id" = String, Path),
        ("from" = Option<String>, Query, description = "Old revision number (default: the current one minus 1)"),
        ("to" = Option<String>, Query, description = "New revision number (default: the current one)"),
    ),
    responses(
        (status = 200, description = "Sentences of what changed and, for each revision, how many active executions are in it", body = Value),
        (status = 400, description = "`from` or `to` that are not revision numbers", body = crate::error::ErrorResponse),
        (status = 404, description = "Revision does not exist or flow belongs to another org", body = crate::error::ErrorResponse),
        (status = 409, description = "Flow without a published revision (`flow_not_published`) or IR that does not match the text (`ir_divergent`)", body = crate::error::ErrorResponse),
    )
)]
pub async fn diff(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<FlowPath>,
    Query(q): Query<DiffQuery>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<FlowId>(&c.flow_id)?;
    let flow = e.store.flows().get(org, id)?;
    let number = |text: &str, field: &'static str| -> Result<u64, ApiError> {
        text.parse::<u64>().map_err(|_| {
            ApiError::invalid(format!("`{text}` is not a revision number"))
                .with_details(json!({ "field": field, "value": text }))
        })
    };
    let to = match q.to.as_deref() {
        Some(text) if !text.is_empty() => Some(number(text, "to")?),
        _ => None,
    };
    let from = match q.from.as_deref() {
        Some(text) if !text.is_empty() => Some(number(text, "from")?),
        _ => None,
    };
    let ops = FlowOperations::new(&e.store, &e.flow_cache, &e.config);
    let comparison = ops.compare(org, &flow, from, to)?;
    Ok(Json(comparison_json(id, &comparison)))
}

#[doc = " `GET /flows/{flow_id}/preview?step=`: prompt block the agent would see at that step."]
#[utoipa::path(
    get,
    path = "/admin/v1/orgs/{org_id}/flows/{flow_id}/preview",
    tag = "flows",
    operation_id = "flows_preview",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
        ("flow_id" = String, Path),
        ("step" = Option<String>, Query, description = "Step id; default: the start step"),
    ),
    responses(
        (status = 200, description = "Prompt block the agent would see at that step, with the revision used", body = Value),
        (status = 404, description = "Step does not exist in the flow, or flow belongs to another org", body = crate::error::ErrorResponse),
        (status = 409, description = "IR that does not match the published text (`ir_divergent`)", body = crate::error::ErrorResponse),
    )
)]
pub async fn preview(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<FlowPath>,
    Query(q): Query<PreviewQuery>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<FlowId>(&c.flow_id)?;
    let flow = e.store.flows().get(org, id)?;
    let ops = FlowOperations::new(&e.store, &e.flow_cache, &e.config);
    let preview = ops.preview(org, &flow, q.step.as_deref())?;
    Ok(Json(preview_json(&preview)))
}

#[doc = " `POST /flows/format`: returns the script in canonical form (or the errors, if it does not compile)."]
#[utoipa::path(
    post,
    path = "/admin/v1/orgs/{org_id}/flows/format",
    tag = "flows",
    operation_id = "flows_format",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
    ),
    request_body = ScriptData,
    responses(
        (status = 200, description = "Script in canonical form (`source`)", body = Value),
        (status = 400, description = "Body without `source`", body = crate::error::ErrorResponse),
        (status = 422, description = "Script does not compile (`invalid_flow`), with the list of diagnostics", body = crate::error::ErrorResponse),
    )
)]
pub async fn format(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<OrgPath>,
    body: Result<Json<ScriptData>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let Json(d) = body
        .map_err(|_| ApiError::invalid("invalid JSON body: use {\"source\": \"<flow script>\"}"))?;
    if d.source.trim().is_empty() {
        return Err(ApiError::validation(
            "source",
            "send the script text in `source`",
        ));
    }
    let ops = FlowOperations::new(&e.store, &e.flow_cache, &e.config);
    let text = ops.format(&d.source)?;
    Ok(Json(json!({ "source": text })))
}
