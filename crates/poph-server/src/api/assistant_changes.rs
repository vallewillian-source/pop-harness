use axum::Json;
use axum::Router;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use poph_store::{
    AssistantRisk, AssistantThread, AssistantTrayItem, AssistantTrayKind, AssistantTrayState,
    NewAssistantTrayItem, NewKnowledgeItem, NewProduct,
};
use poph_types::{
    AssistantThreadId, AssistantTrayItemId, FileId, KnowledgeGroupId, OrgId, ProductCategoryId,
    TurnId,
};
use serde::Deserialize;
use serde_json::{Value, json};
use utoipa::ToSchema;

use super::ListJson;
use super::assistant::scoped_org;
use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

const LIMIT_SUMMARY: usize = 500;
const LIMIT_DIFF: usize = 16 * 1024;
const LIMIT_PAYLOAD: usize = 64 * 1024;
const LIMIT_IMPORT_ROWS: usize = 200;

pub fn routes() -> Router<ServerState> {
    Router::new()
        .route(
            "/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}/tray",
            get(list).post(create),
        )
        .route(
            "/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}/tray/{item_id}",
            delete(remove),
        )
        .route(
            "/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}/tray/approve",
            post(approve),
        )
}

#[derive(Debug, Deserialize)]
pub struct TrayPath {
    org_id: String,
    thread_id: String,
}

#[derive(Debug, Deserialize)]
pub struct TrayItemPath {
    org_id: String,
    thread_id: String,
    item_id: String,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = AssistantTrayItemData)]
pub struct CreateTrayItemBody {
    kind: String,
    summary: String,
    #[serde(default)]
    payload: Value,
    risk: String,
    #[serde(default)]
    destructive: bool,
    #[serde(default)]
    affordance_id: Option<String>,
    #[serde(default)]
    diff: Option<String>,
    #[serde(default)]
    turn_id: Option<String>,
}

#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = AssistantTrayApproveData)]
pub struct ApproveBody {
    items: Vec<String>,
    #[serde(default)]
    auth_time: Option<i64>,
}

fn thread_of(
    state: &ServerState,
    identity: &Identity,
    org: OrgId,
    raw: &str,
) -> Result<AssistantThread, ApiError> {
    let id = parse_path_id::<AssistantThreadId>(raw)?;
    Ok(state.store.assistant().get(org, &identity.actor_id(), id)?)
}

fn item_json(item: &AssistantTrayItem) -> Value {
    let payload = serde_json::from_str::<Value>(&item.payload).unwrap_or(Value::Null);
    json!({
        "id": item.id.to_string(),
        "thread_id": item.thread_id.to_string(),
        "turn_id": item.turn_id.to_string(),
        "kind": item.kind.as_text(),
        "affordance_id": item.affordance_id,
        "summary": item.summary,
        "diff": item.diff,
        "risk": item.risk.as_text(),
        "destructive": item.destructive,
        "state": item.state.as_text(),
        "payload": payload,
        "error": item.error,
        "created_at": item.created_at,
        "updated_at": item.updated_at,
        "applied_at": item.applied_at,
        "version": item.version,
    })
}

pub(super) fn items_json(items: &[AssistantTrayItem]) -> Vec<Value> {
    items.iter().map(item_json).collect()
}

fn kind_of(raw: &str) -> Result<AssistantTrayKind, ApiError> {
    match raw.trim() {
        "ui" => Ok(AssistantTrayKind::Ui),
        "server" => Ok(AssistantTrayKind::Server),
        _ => Err(ApiError::validation("kind", "use ui or server")),
    }
}

fn risk_of(raw: &str) -> Result<AssistantRisk, ApiError> {
    match raw.trim() {
        "R1" => Ok(AssistantRisk::R1),
        "R2" => Ok(AssistantRisk::R2),
        "R3" => Ok(AssistantRisk::R3),
        _ => Err(ApiError::validation("risk", "use R1, R2 or R3")),
    }
}

fn summary_of(raw: String) -> Result<String, ApiError> {
    let value = raw.trim().to_owned();
    if value.is_empty() {
        return Err(ApiError::validation(
            "summary",
            "provide a non-empty summary",
        ));
    }
    if value.chars().count() > LIMIT_SUMMARY {
        return Err(ApiError::validation(
            "summary",
            format!("provide up to {LIMIT_SUMMARY} characters"),
        ));
    }
    Ok(value)
}

fn payload_of(raw: Value) -> Result<Value, ApiError> {
    match raw {
        Value::Null => Ok(json!({})),
        Value::Object(_) => {
            let encoded = raw.to_string();
            if encoded.len() > LIMIT_PAYLOAD {
                return Err(ApiError::validation(
                    "payload",
                    format!("keep the payload under {LIMIT_PAYLOAD} bytes"),
                ));
            }
            Ok(raw)
        }
        _ => Err(ApiError::validation("payload", "send a JSON object")),
    }
}

fn diff_of(raw: Option<String>) -> Result<String, ApiError> {
    let value = raw.unwrap_or_default();
    if value.len() > LIMIT_DIFF {
        return Err(ApiError::validation(
            "diff",
            format!("keep the diff under {LIMIT_DIFF} bytes"),
        ));
    }
    Ok(value)
}

fn turn_of(
    state: &ServerState,
    org: OrgId,
    thread: &AssistantThread,
    raw: Option<String>,
) -> Result<TurnId, ApiError> {
    match raw {
        Some(value) => value
            .parse::<TurnId>()
            .map_err(|_| ApiError::validation("turn_id", "provide a turn id")),
        None => Ok(state
            .store
            .turns()
            .latest(org, thread.conversation_id)?
            .map(|turn| turn.id)
            .unwrap_or_else(TurnId::generate)),
    }
}

#[utoipa::path(get, path="/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}/tray", tag="assistant", operation_id="assistant_tray_list", security(("bearer"=[])), params(("org_id"=String, Path), ("thread_id"=String, Path)), responses((status=200, description="Tray items of the thread: pending first, then recent applied", body=ListJson<Value>), (status=404, description="Thread outside the caller or assistant disabled", body=crate::error::ErrorResponse)))]
pub async fn list(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<TrayPath>,
) -> Result<Json<ListJson<Value>>, ApiError> {
    let org = scoped_org(&state, &identity, &path.org_id)?;
    let thread = thread_of(&state, &identity, org, &path.thread_id)?;
    let items = state.store.assistant().list_tray_items(org, thread.id)?;
    Ok(Json(ListJson {
        items: items_json(&items),
        next_cursor: None,
    }))
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}/tray", tag="assistant", operation_id="assistant_tray_create", security(("bearer"=[])), params(("org_id"=String, Path), ("thread_id"=String, Path)), request_body=CreateTrayItemBody, responses((status=201, description="Tray item created", body=Value), (status=404, description="Thread outside the caller or assistant disabled", body=crate::error::ErrorResponse), (status=422, description="Invalid item", body=crate::error::ErrorResponse)))]
pub async fn create(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<TrayPath>,
    parsed: Result<Json<CreateTrayItemBody>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let org = scoped_org(&state, &identity, &path.org_id)?;
    let thread = thread_of(&state, &identity, org, &path.thread_id)?;
    let data = parsed.map(|Json(data)| data).map_err(|_| {
        ApiError::validation("body", "send a JSON object with the tray item fields")
    })?;
    let kind = kind_of(&data.kind)?;
    let risk = risk_of(&data.risk)?;
    let summary = summary_of(data.summary)?;
    let diff = diff_of(data.diff)?;
    let mut payload = payload_of(data.payload)?;
    if kind == AssistantTrayKind::Ui {
        let conversation = state
            .store
            .conversations()
            .get(org, thread.conversation_id)?;
        if payload.get("conversation_version").is_none() {
            payload["conversation_version"] = json!(conversation.version);
        }
    }
    let turn_id = turn_of(&state, org, &thread, data.turn_id)?;
    let item = state.store.assistant().create_tray_item(
        org,
        NewAssistantTrayItem {
            thread_id: thread.id,
            turn_id,
            kind,
            affordance_id: data.affordance_id,
            summary,
            diff,
            risk,
            destructive: data.destructive,
            payload: payload.to_string(),
        },
    )?;
    Ok((StatusCode::CREATED, Json(item_json(&item))))
}

#[utoipa::path(delete, path="/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}/tray/{item_id}", tag="assistant", operation_id="assistant_tray_delete", security(("bearer"=[])), params(("org_id"=String, Path), ("thread_id"=String, Path), ("item_id"=String, Path)), responses((status=200, description="Tray item removed", body=Value), (status=404, description="Thread or item outside the caller, or assistant disabled", body=crate::error::ErrorResponse)))]
pub async fn remove(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<TrayItemPath>,
) -> Result<Json<Value>, ApiError> {
    let org = scoped_org(&state, &identity, &path.org_id)?;
    let thread = thread_of(&state, &identity, org, &path.thread_id)?;
    let item_id = parse_path_id::<AssistantTrayItemId>(&path.item_id)?;
    state
        .store
        .assistant()
        .delete_tray_item(org, thread.id, item_id)?;
    Ok(Json(
        json!({ "removed": true, "thread_id": thread.id.to_string(), "item_id": item_id.to_string() }),
    ))
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}/tray/approve", tag="assistant", operation_id="assistant_tray_approve", security(("bearer"=[])), params(("org_id"=String, Path), ("thread_id"=String, Path)), request_body=ApproveBody, responses((status=200, description="Items applied, stale or failed", body=Value), (status=403, description="Destructive item without a fresh `auth_time` (`reauth_required`)", body=crate::error::ErrorResponse), (status=404, description="Thread or item outside the caller, or assistant disabled", body=crate::error::ErrorResponse), (status=422, description="Empty selection or invalid item id", body=crate::error::ErrorResponse)))]
pub async fn approve(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<TrayPath>,
    parsed: Result<Json<ApproveBody>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let org = scoped_org(&state, &identity, &path.org_id)?;
    let thread = thread_of(&state, &identity, org, &path.thread_id)?;
    let data = parsed.map(|Json(data)| data).map_err(|_| {
        ApiError::validation("body", "send a JSON object with the item ids to approve")
    })?;
    let _ = data.auth_time;
    if data.items.is_empty() {
        return Err(ApiError::validation(
            "items",
            "select at least one tray item",
        ));
    }
    let mut wanted = Vec::with_capacity(data.items.len());
    for raw in &data.items {
        let id = raw
            .parse::<AssistantTrayItemId>()
            .map_err(|_| ApiError::validation("items", "one of the item ids is not valid"))?;
        if !wanted.contains(&id) {
            wanted.push(id);
        }
    }
    let mut selected = Vec::with_capacity(wanted.len());
    for id in wanted {
        selected.push(state.store.assistant().get_tray_item(org, thread.id, id)?);
    }
    let needs_reauth = selected
        .iter()
        .any(|item| item.destructive && item.state == AssistantTrayState::Pending);
    if needs_reauth && !reauth_is_fresh(&state, &identity) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "reauth_required",
            "reauthenticate before approving a destructive change",
        )
        .with_details(json!({
            "reauth_max_age_s": state.config.assistant.reauth_max_age_s,
            "items": selected.iter().map(|item| item.id.to_string()).collect::<Vec<_>>(),
        })));
    }
    let conversation = state
        .store
        .conversations()
        .get(org, thread.conversation_id)?;
    let mut applied = 0_usize;
    let mut stale = 0_usize;
    for item in selected {
        if item.state != AssistantTrayState::Pending {
            continue;
        }
        if stale_bound(item.kind, &item.payload, conversation.version) {
            if state
                .store
                .assistant()
                .mark_tray_stale(org, thread.id, item.id, item.version)?
            {
                stale += 1;
            }
            continue;
        }
        if !state
            .store
            .assistant()
            .claim_tray_item(org, thread.id, item.id, item.version)?
        {
            continue;
        }
        let via = format!("assistant:{}", item.turn_id);
        let outcome = match item.kind {
            AssistantTrayKind::Ui => Ok(()),
            AssistantTrayKind::Server => {
                execute_server_item(&state, &identity, org, &item, &via).await
            }
        };
        match outcome {
            Ok(()) => {
                super::audit::register_via(
                    &state,
                    &identity,
                    Some(org),
                    "assistant_tray_apply",
                    "assistant tray item",
                    item.id.to_string(),
                    Some(via),
                )?;
                applied += 1;
            }
            Err(error) => {
                state.store.assistant().fail_claimed_tray_item(
                    org,
                    thread.id,
                    item.id,
                    item.version + 1,
                    error,
                )?;
            }
        }
    }
    let items = state.store.assistant().list_tray_items(org, thread.id)?;
    let payload = json!({
        "thread_id": thread.id.to_string(),
        "items": items_json(&items),
    });
    state.store.org_events().record(
        org,
        poph_store::NewOrgEvent {
            conversation_id: Some(thread.conversation_id),
            kind: "tray.update",
            payload: payload.to_string(),
        },
    )?;
    Ok(Json(json!({
        "thread_id": thread.id.to_string(),
        "applied": applied,
        "stale": stale,
        "items": items_json(&items),
    })))
}

fn reauth_is_fresh(state: &ServerState, identity: &Identity) -> bool {
    let Some(auth_time) = identity.auth_time() else {
        return false;
    };
    let now = state.store.now() / 1000;
    now.saturating_sub(auth_time) <= state.config.assistant.reauth_max_age_s as i64
}

fn stale_bound(kind: AssistantTrayKind, payload: &str, current: u64) -> bool {
    if kind != AssistantTrayKind::Ui {
        return false;
    }
    let Ok(value) = serde_json::from_str::<Value>(payload) else {
        return false;
    };
    let Some(bound) = value.get("conversation_version").and_then(Value::as_u64) else {
        return false;
    };
    bound != current
}

async fn execute_server_item(
    state: &ServerState,
    identity: &Identity,
    org: OrgId,
    item: &AssistantTrayItem,
    via: &str,
) -> Result<(), String> {
    let payload: Value = serde_json::from_str(&item.payload)
        .map_err(|error| format!("the item payload is not valid JSON: {error}"))?;
    let operation = payload
        .get("operation")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let file_id = payload
        .get("file_id")
        .and_then(Value::as_str)
        .ok_or_else(|| "the item payload has no `file_id`".to_owned())?
        .parse::<FileId>()
        .map_err(|error| format!("the item payload has an invalid `file_id`: {error}"))?;
    let file = state
        .store
        .library()
        .by_id(org, file_id)
        .map_err(|error| format!("the attachment is not in the file library: {error}"))?;
    let folder = state.config.blobs();
    let sha256 = file.sha256.clone();
    let bytes =
        tokio::task::spawn_blocking(move || super::content::read_blob(&folder, org, &sha256))
            .await
            .map_err(|_| "the attachment could not be read".to_owned())?
            .map_err(|_| "the attachment content is not available".to_owned())?;
    let document: Value = serde_json::from_slice(&bytes)
        .map_err(|error| format!("the attachment is not valid JSON: {error}"))?;
    let rows = rows_of(&document)?;
    match operation.as_str() {
        "knowledge_import" | "knowledge" | "knowledge_base" | "kb" => {
            let group_id = target_id(&payload, "group_id")?
                .parse::<KnowledgeGroupId>()
                .map_err(|error| format!("the item payload has an invalid `group_id`: {error}"))?;
            for (index, row) in rows.iter().enumerate() {
                let new = knowledge_row(group_id, row, index as i64 + 1)?;
                let created = state
                    .store
                    .knowledge()
                    .create_item(org, new)
                    .map_err(|error| format!("the knowledge item could not be created: {error}"))?;
                super::audit::register_via(
                    state,
                    identity,
                    Some(org),
                    "create",
                    "knowledge item",
                    created.id.to_string(),
                    Some(via.to_owned()),
                )
                .map_err(|error| format!("the knowledge item audit failed: {}", error.code()))?;
            }
        }
        "product_import" | "product" | "products" | "catalog" => {
            let category_id = target_id(&payload, "category_id")?
                .parse::<ProductCategoryId>()
                .map_err(|error| {
                    format!("the item payload has an invalid `category_id`: {error}")
                })?;
            for (index, row) in rows.iter().enumerate() {
                let new = product_row(category_id, row, index as i64 + 1)?;
                let created = state
                    .store
                    .products()
                    .create(org, new)
                    .map_err(|error| format!("the product could not be created: {error}"))?;
                super::audit::register_via(
                    state,
                    identity,
                    Some(org),
                    "create",
                    "product",
                    created.id.to_string(),
                    Some(via.to_owned()),
                )
                .map_err(|error| format!("the product audit failed: {}", error.code()))?;
            }
        }
        other => {
            return Err(format!(
                "the item payload has an unknown `operation`: `{other}`"
            ));
        }
    }
    Ok(())
}

fn rows_of(document: &Value) -> Result<Vec<Value>, String> {
    let rows = match document.get("items").and_then(Value::as_array) {
        Some(rows) => rows.clone(),
        None => document.as_array().cloned().ok_or_else(|| {
            "the attachment must be a JSON array or an object with `items`".to_owned()
        })?,
    };
    if rows.is_empty() {
        return Err("the attachment has no rows".to_owned());
    }
    if rows.len() > LIMIT_IMPORT_ROWS {
        return Err(format!(
            "the attachment has more than {LIMIT_IMPORT_ROWS} rows"
        ));
    }
    Ok(rows)
}

fn target_id(payload: &Value, field: &str) -> Result<String, String> {
    payload
        .get(field)
        .and_then(Value::as_str)
        .or_else(|| {
            payload
                .get("target")
                .and_then(|target| target.get(field))
                .and_then(Value::as_str)
        })
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| format!("the item payload has no `{field}` target"))
}

fn text_field(row: &Value, field: &str) -> Option<String> {
    row.get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn list_field(row: &Value, field: &str) -> Vec<String> {
    row.get(field)
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn knowledge_row(
    group_id: KnowledgeGroupId,
    row: &Value,
    position: i64,
) -> Result<NewKnowledgeItem, String> {
    let title =
        text_field(row, "title").ok_or_else(|| "a knowledge row has no `title`".to_owned())?;
    let content = text_field(row, "content")
        .or_else(|| text_field(row, "text"))
        .ok_or_else(|| format!("the knowledge row `{title}` has no `content`"))?;
    Ok(NewKnowledgeItem {
        group_id,
        title,
        content,
        tags: list_field(row, "tags"),
        position,
    })
}

fn product_row(
    category_id: ProductCategoryId,
    row: &Value,
    _position: i64,
) -> Result<NewProduct, String> {
    let name = text_field(row, "name").ok_or_else(|| "a product row has no `name`".to_owned())?;
    Ok(NewProduct {
        category_id: Some(category_id),
        name,
        slug: None,
        aliases: list_field(row, "aliases"),
        description: text_field(row, "description").unwrap_or_default(),
        price_text: text_field(row, "price_text").unwrap_or_default(),
        price_cents: row.get("price_cents").and_then(Value::as_i64).unwrap_or(0),
        unit: text_field(row, "unit").unwrap_or_default(),
        includes: text_field(row, "includes").unwrap_or_default(),
        exclui: text_field(row, "excludes")
            .or_else(|| text_field(row, "exclui"))
            .unwrap_or_default(),
        conditions: text_field(row, "conditions").unwrap_or_default(),
        tags: list_field(row, "tags"),
    })
}

#[cfg(test)]
mod tests {
    use super::{rows_of, stale_bound, target_id};
    use poph_store::AssistantTrayKind;
    use serde_json::json;

    #[test]
    fn accepts_a_json_array_and_an_items_object() {
        assert_eq!(rows_of(&json!([{ "title": "a" }])).unwrap().len(), 1);
        assert_eq!(
            rows_of(&json!({ "items": [{ "title": "a" }] }))
                .unwrap()
                .len(),
            1
        );
        assert!(rows_of(&json!({})).is_err());
    }

    #[test]
    fn reads_a_target_from_the_top_level_or_nested() {
        assert_eq!(
            target_id(&json!({ "group_id": "g" }), "group_id").unwrap(),
            "g"
        );
        assert_eq!(
            target_id(&json!({ "target": { "group_id": "g" } }), "group_id").unwrap(),
            "g"
        );
    }

    #[test]
    fn only_a_ui_item_bound_to_an_old_version_is_stale() {
        assert!(stale_bound(
            AssistantTrayKind::Ui,
            "{\"conversation_version\":1}",
            2
        ));
        assert!(!stale_bound(
            AssistantTrayKind::Ui,
            "{\"conversation_version\":2}",
            2
        ));
        assert!(!stale_bound(
            AssistantTrayKind::Server,
            "{\"conversation_version\":1}",
            2
        ));
    }
}
