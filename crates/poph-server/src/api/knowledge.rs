use super::{ListJson, PageQuery, if_match_version, next_cursor, request_status};
use crate::{
    auth::Identity,
    error::{ApiError, id_from_url as parse_path_id},
    state::ServerState,
};
use axum::{
    Json,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::{HeaderMap, StatusCode},
};
use poph_store::{KnowledgeGroup, KnowledgeGroupChange, NewKnowledgeGroup};
use poph_types::{KnowledgeGroupId, OrgId};
use serde::Deserialize;
use serde_json::{Value, json};
use utoipa::ToSchema;

#[derive(Deserialize)]
pub struct PathParams {
    org_id: String,
    group_id: Option<String>,
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Data {
    name: Option<String>,
    description: Option<String>,
    status: Option<String>,
}
fn ids(c: PathParams, ident: &Identity) -> Result<(OrgId, Option<KnowledgeGroupId>), ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    Ok((
        org,
        c.group_id
            .as_deref()
            .map(|s| {
                s.parse::<KnowledgeGroupId>()
                    .map_err(|_| ApiError::invalid("invalid group id"))
            })
            .transpose()?,
    ))
}
fn group(g: &KnowledgeGroup) -> Value {
    json!({"id":g.id.to_string(),"org_id":g.org_id.to_string(),"name":g.name,"description":g.description,"status":g.status.as_text(),"version":g.version,"created_at":g.created_at,"updated_at":g.updated_at})
}
#[utoipa::path(operation_id = "knowledge_list", get,path="/admin/v1/orgs/{org_id}/knowledge",tag="knowledge",params(("org_id"=String,Path),("limit"=Option<u32>,Query),("cursor"=Option<String>,Query)),security(("bearer"=[])),responses((status=200,description="Groups",body=ListJson<Value>)))]
pub async fn list(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<PathParams>,
    q: Result<Query<PageQuery>, QueryRejection>,
) -> Result<Json<ListJson<Value>>, ApiError> {
    let (org, _) = ids(c, &ident)?;
    let Query(q) = q.map_err(|_| ApiError::invalid("invalid pagination parameters"))?;
    let p = q.page()?;
    let items: Vec<_> = e
        .store
        .knowledge()
        .list_groups(org, p)?
        .iter()
        .map(group)
        .collect();
    let next_cursor = next_cursor(&items, p.limit, |v| {
        v["id"].as_str().unwrap_or_default().to_owned()
    });
    Ok(Json(ListJson { items, next_cursor }))
}
#[utoipa::path(operation_id = "knowledge_show", get,path="/admin/v1/orgs/{org_id}/knowledge/{group_id}",tag="knowledge",params(("org_id"=String,Path),("group_id"=String,Path)),security(("bearer"=[])),responses((status=200,description="Group",body=Value)))]
pub async fn show(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<PathParams>,
) -> Result<Json<Value>, ApiError> {
    let (org, id) = ids(c, &ident)?;
    let id = id.ok_or_else(|| ApiError::invalid("group missing"))?;
    let mut value = group(&e.store.knowledge().get_group(org, id)?);
    let agents = e.store.knowledge().agents_from_group(org, id)?;
    value["agents"] = json!(agents.iter().map(ToString::to_string).collect::<Vec<_>>());
    Ok(Json(value))
}
#[utoipa::path(operation_id = "knowledge_create", post,path="/admin/v1/orgs/{org_id}/knowledge",tag="knowledge",params(("org_id"=String,Path)),security(("bearer"=[])),request_body=Data,responses((status=201,description="Created",body=Value)))]
pub async fn create(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<PathParams>,
    body: Result<Json<Data>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let (org, _) = ids(c, &ident)?;
    let Json(d) = body.map_err(|_| ApiError::invalid("invalid JSON body"))?;
    if d.status.is_some() {
        return Err(ApiError::invalid("status is not accepted at creation"));
    }
    let g = e.store.knowledge().create_group(
        org,
        NewKnowledgeGroup {
            name: d
                .name
                .ok_or_else(|| ApiError::invalid("name is required"))?,
            description: d.description.unwrap_or_default(),
        },
    )?;
    super::audit::register(
        &e,
        &ident,
        Some(org),
        "create",
        "knowledge_group",
        g.id.to_string(),
    )?;
    Ok((StatusCode::CREATED, Json(group(&g))))
}
#[utoipa::path(operation_id = "knowledge_update", patch,path="/admin/v1/orgs/{org_id}/knowledge/{group_id}",tag="knowledge",params(("org_id"=String,Path),("group_id"=String,Path),("If-Match"=String,Header)),security(("bearer"=[])),request_body=Data,responses((status=200,description="Changed",body=Value),(status=412,description="Conflict",body=crate::error::ErrorResponse)))]
pub async fn update(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<PathParams>,
    h: HeaderMap,
    body: Result<Json<Data>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let (org, id) = ids(c, &ident)?;
    let id = id.ok_or_else(|| ApiError::invalid("group missing"))?;
    let version = if_match_version(&h, "group")?;
    let Json(d) = body.map_err(|_| ApiError::invalid("invalid JSON body"))?;
    let g = e.store.knowledge().update_group(
        org,
        id,
        version,
        KnowledgeGroupChange {
            name: d.name,
            description: d.description,
            status: d.status.as_deref().map(request_status).transpose()?,
        },
    )?;
    super::audit::register(
        &e,
        &ident,
        Some(org),
        "update",
        "knowledge_group",
        id.to_string(),
    )?;
    let notice = group_notice(&e, org, id).await;
    let mut value = group(&g);
    value["index_warning"] = json!(notice);
    Ok(Json(value))
}
#[utoipa::path(operation_id = "knowledge_delete", delete,path="/admin/v1/orgs/{org_id}/knowledge/{group_id}",tag="knowledge",params(("org_id"=String,Path),("group_id"=String,Path),("force"=Option<bool>,Query)),security(("bearer"=[])),responses((status=200,description="Deleted",body=Value)))]
pub async fn delete(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<PathParams>,
    q: Result<Query<ConfirmExclusion>, QueryRejection>,
) -> Result<Json<Value>, ApiError> {
    let (org, id) = ids(c, &ident)?;
    let id = id.ok_or_else(|| ApiError::invalid("group missing"))?;
    let Query(q) = q.map_err(|_| ApiError::invalid("invalid force parameter"))?;
    if !q.force.unwrap_or(false) {
        return Err(ApiError::conflict(
            "group may contain items and links; confirm with force=true",
        ));
    }
    let agents = e.store.knowledge().agents_from_group(org, id)?;
    e.store.knowledge().delete_group(org, id)?;
    super::audit::register(
        &e,
        &ident,
        Some(org),
        "delete",
        "knowledge_group",
        id.to_string(),
    )?;
    let notice = sync_notice(&e, org, agents).await;
    Ok(Json(
        json!({"removed":true,"id":id.to_string(),"index_warning":notice}),
    ))
}

#[derive(Deserialize)]
pub struct ConfirmExclusion {
    force: Option<bool>,
}

#[derive(Deserialize)]
pub struct ItemPath {
    org_id: String,
    group_id: String,
    item_id: Option<String>,
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = ItemData)]
pub struct ItemData {
    group_id: Option<String>,
    title: Option<String>,
    content: Option<String>,
    tags: Option<Vec<String>>,
    position: Option<i64>,
    status: Option<String>,
}
fn ids_item(
    c: ItemPath,
    ident: &Identity,
) -> Result<(OrgId, KnowledgeGroupId, Option<poph_types::KnowledgeItemId>), ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let group = c
        .group_id
        .parse()
        .map_err(|_| ApiError::invalid("invalid group id"))?;
    let item = c
        .item_id
        .map(|s| s.parse().map_err(|_| ApiError::invalid("invalid item id")))
        .transpose()?;
    Ok((org, group, item))
}
fn item_json(i: &poph_store::KnowledgeItem) -> Value {
    json!({"id":i.id.to_string(),"org_id":i.org_id.to_string(),"group_id":i.group_id.to_string(),"title":i.title,"content":i.content,"tags":i.tags,"position":i.position,"status":i.status.as_text(),"version":i.version,"created_at":i.created_at,"updated_at":i.updated_at})
}
fn check_item(
    e: &ServerState,
    org: OrgId,
    group: KnowledgeGroupId,
    id: poph_types::KnowledgeItemId,
) -> Result<poph_store::KnowledgeItem, ApiError> {
    let i = e.store.knowledge().get_item(org, id)?;
    if i.group_id != group {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "not_found",
            "item does not belong to the group",
        ));
    }
    Ok(i)
}
#[utoipa::path(operation_id = "knowledge_list_items", get,path="/admin/v1/orgs/{org_id}/knowledge/{group_id}/items",tag="knowledge",params(("org_id"=String,Path),("group_id"=String,Path),("limit"=Option<u32>,Query),("cursor"=Option<String>,Query)),security(("bearer"=[])),responses((status=200,description="Items",body=ListJson<Value>)))]
pub async fn list_items(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<ItemPath>,
    q: Result<Query<PageQuery>, QueryRejection>,
) -> Result<Json<ListJson<Value>>, ApiError> {
    let (org, g, _) = ids_item(c, &ident)?;
    e.store.knowledge().get_group(org, g)?;
    let Query(q) = q.map_err(|_| ApiError::invalid("invalid pagination parameters"))?;
    let p = q.page()?;
    let items: Vec<_> = e
        .store
        .knowledge()
        .list_items_by_id(org, g, p)?
        .iter()
        .map(item_json)
        .collect();
    let next_cursor = next_cursor(&items, p.limit, |v| {
        v["id"].as_str().unwrap_or_default().to_owned()
    });
    Ok(Json(ListJson { items, next_cursor }))
}
#[utoipa::path(operation_id = "knowledge_show_item", get,path="/admin/v1/orgs/{org_id}/knowledge/{group_id}/items/{item_id}",tag="knowledge",params(("org_id"=String,Path),("group_id"=String,Path),("item_id"=String,Path)),security(("bearer"=[])),responses((status=200,description="Item",body=Value)))]
pub async fn show_item(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<ItemPath>,
) -> Result<Json<Value>, ApiError> {
    let (org, g, id) = ids_item(c, &ident)?;
    Ok(Json(item_json(&check_item(
        &e,
        org,
        g,
        id.ok_or_else(|| ApiError::invalid("item missing"))?,
    )?)))
}
#[utoipa::path(operation_id = "knowledge_create_item", post,path="/admin/v1/orgs/{org_id}/knowledge/{group_id}/items",tag="knowledge",params(("org_id"=String,Path),("group_id"=String,Path)),security(("bearer"=[])),request_body=ItemData,responses((status=201,description="Created",body=Value)))]
pub async fn create_item(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<ItemPath>,
    body: Result<Json<ItemData>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let (org, g, _) = ids_item(c, &ident)?;
    let Json(d) = body.map_err(|_| ApiError::invalid("invalid JSON body"))?;
    if d.status.is_some() || d.group_id.is_some() {
        return Err(ApiError::invalid(
            "status and group_id are not accepted at creation",
        ));
    }
    let i = e.store.knowledge().create_item(
        org,
        poph_store::NewKnowledgeItem {
            group_id: g,
            title: d
                .title
                .ok_or_else(|| ApiError::invalid("title is required"))?,
            content: d
                .content
                .ok_or_else(|| ApiError::invalid("content is required"))?,
            tags: d.tags.unwrap_or_default(),
            position: d.position.unwrap_or_default(),
        },
    )?;
    super::audit::register(
        &e,
        &ident,
        Some(org),
        "create",
        "knowledge_item",
        i.id.to_string(),
    )?;
    let notice = group_notice(&e, org, g).await;
    let mut value = item_json(&i);
    value["index_warning"] = json!(notice);
    Ok((StatusCode::CREATED, Json(value)))
}
#[utoipa::path(operation_id = "knowledge_update_item", patch,path="/admin/v1/orgs/{org_id}/knowledge/{group_id}/items/{item_id}",tag="knowledge",params(("org_id"=String,Path),("group_id"=String,Path),("item_id"=String,Path),("If-Match"=String,Header)),security(("bearer"=[])),request_body=ItemData,responses((status=200,description="Changed",body=Value),(status=412,description="Conflict",body=crate::error::ErrorResponse)))]
pub async fn update_item(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<ItemPath>,
    h: HeaderMap,
    body: Result<Json<ItemData>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let (org, g, id) = ids_item(c, &ident)?;
    let id = id.ok_or_else(|| ApiError::invalid("item missing"))?;
    check_item(&e, org, g, id)?;
    let version = if_match_version(&h, "item")?;
    let Json(d) = body.map_err(|_| ApiError::invalid("invalid JSON body"))?;
    let new_group = d
        .group_id
        .as_deref()
        .map(|v| {
            v.parse::<KnowledgeGroupId>()
                .map_err(|_| ApiError::invalid("invalid group id"))
        })
        .transpose()?;
    let i = e.store.knowledge().update_item(
        org,
        id,
        version,
        poph_store::KnowledgeItemChange {
            group_id: new_group,
            title: d.title,
            content: d.content,
            tags: d.tags,
            position: d.position,
            status: d.status.as_deref().map(request_status).transpose()?,
        },
    )?;
    super::audit::register(
        &e,
        &ident,
        Some(org),
        "update",
        "knowledge_item",
        id.to_string(),
    )?;
    let notice = group_notice(&e, org, g).await;
    let notice_new = match new_group {
        Some(other) if other != g => group_notice(&e, org, other).await,
        _ => None,
    };
    let mut value = item_json(&i);
    value["index_warning"] = json!(notice.or(notice_new));
    Ok(Json(value))
}
#[utoipa::path(operation_id = "knowledge_delete_item", delete,path="/admin/v1/orgs/{org_id}/knowledge/{group_id}/items/{item_id}",tag="knowledge",params(("org_id"=String,Path),("group_id"=String,Path),("item_id"=String,Path)),security(("bearer"=[])),responses((status=200,description="Deleted",body=Value)))]
pub async fn delete_item(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<ItemPath>,
) -> Result<Json<Value>, ApiError> {
    let (org, g, id) = ids_item(c, &ident)?;
    let id = id.ok_or_else(|| ApiError::invalid("item missing"))?;
    check_item(&e, org, g, id)?;
    e.store.knowledge().delete_item(org, id)?;
    super::audit::register(
        &e,
        &ident,
        Some(org),
        "delete",
        "knowledge_item",
        id.to_string(),
    )?;
    let notice = group_notice(&e, org, g).await;
    Ok(Json(
        json!({"removed":true,"id":id.to_string(),"index_warning":notice}),
    ))
}

#[derive(Deserialize)]
pub struct AgentPath {
    org_id: String,
    agent_id: String,
    group_id: Option<String>,
}
fn agent_ids(
    c: AgentPath,
    ident: &Identity,
) -> Result<(OrgId, poph_types::AgentId, Option<KnowledgeGroupId>), ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let agent_id = parse_path_id::<poph_types::AgentId>(&c.agent_id)?;
    let group = c
        .group_id
        .as_deref()
        .map(|s| {
            s.parse::<KnowledgeGroupId>()
                .map_err(|_| ApiError::invalid("invalid group id"))
        })
        .transpose()?;
    Ok((org, agent_id, group))
}

#[utoipa::path(operation_id = "knowledge_link", post,path="/admin/v1/orgs/{org_id}/agents/{agent_id}/knowledge/{group_id}",tag="knowledge",params(("org_id"=String,Path),("agent_id"=String,Path),("group_id"=String,Path)),security(("bearer"=[])),responses((status=200,description="Link created",body=Value)))]
pub async fn link(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<AgentPath>,
) -> Result<Json<Value>, ApiError> {
    let (org, agent_id, group) = agent_ids(c, &ident)?;
    super::integrations::reject_reserved_agent(&e.store, org, agent_id)?;
    let group = group.ok_or_else(|| ApiError::invalid("group missing"))?;
    e.store.knowledge().link_agent(org, agent_id, group)?;
    super::audit::register(
        &e,
        &ident,
        Some(org),
        "link",
        "knowledge_group",
        group.to_string(),
    )?;
    let notice = sync_notice(&e, org, vec![agent_id]).await;
    Ok(Json(
        json!({"agent":agent_id.to_string(),"group":group.to_string(),"linked":true,"index_warning":notice}),
    ))
}
#[utoipa::path(operation_id = "knowledge_unlink", delete,path="/admin/v1/orgs/{org_id}/agents/{agent_id}/knowledge/{group_id}",tag="knowledge",params(("org_id"=String,Path),("agent_id"=String,Path),("group_id"=String,Path)),security(("bearer"=[])),responses((status=200,description="Link removed",body=Value)))]
pub async fn unlink(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<AgentPath>,
) -> Result<Json<Value>, ApiError> {
    let (org, agent_id, group) = agent_ids(c, &ident)?;
    let group = group.ok_or_else(|| ApiError::invalid("group missing"))?;
    super::integrations::reject_reserved_agent(&e.store, org, agent_id)?;
    e.store.knowledge().get_group(org, group)?;
    let change = e.store.knowledge().unlink_agent(org, agent_id, group)?;
    super::audit::register(
        &e,
        &ident,
        Some(org),
        "unlink",
        "knowledge_group",
        group.to_string(),
    )?;
    let notice = sync_notice(&e, org, vec![agent_id]).await;
    Ok(Json(
        json!({"agent":agent_id.to_string(),"group":group.to_string(),"linked":false,"changed":change,"index_warning":notice}),
    ))
}
#[utoipa::path(operation_id = "knowledge_reindex", post,path="/admin/v1/orgs/{org_id}/agents/{agent_id}/knowledge/reindex",tag="knowledge",params(("org_id"=String,Path),("agent_id"=String,Path)),security(("bearer"=[])),responses((status=200,description="Index synchronized",body=Value)))]
pub async fn reindex(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<AgentPath>,
) -> Result<Json<Value>, ApiError> {
    let (org, agent_id, _) = agent_ids(c, &ident)?;
    super::integrations::reject_reserved_agent(&e.store, org, agent_id)?;
    let r = synchronise(&e, org, agent_id).await?;
    super::audit::register(
        &e,
        &ident,
        Some(org),
        "reindex",
        "agent",
        agent_id.to_string(),
    )?;
    Ok(Json(
        json!({"agent":agent_id.to_string(),"indexed":{"items_new":r.new_items,"items_changed":r.changed_items,"items_unchanged":r.unchanged_items,"items_removed":r.removed_items,"embeddings_generated":r.generated_embeddings,"passages_stored":r.stored_chunks}}),
    ))
}

async fn synchronise(
    e: &ServerState,
    org: OrgId,
    agent_id: poph_types::AgentId,
) -> Result<poph_rag::IndexReport, ApiError> {
    use poph_rag::{
        Embedder, EmbeddingQueue, Index, IndexConfig, ModelConfig, OrtEmbedder, QueueConfig,
        QueuedEmbedder,
    };
    use std::sync::Arc;
    static SINCRONIZACAO: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = SINCRONIZACAO.lock().await;
    let config = ModelConfig {
        directory: e.config.models(),
        ..ModelConfig::default()
    };
    let model = tokio::task::spawn_blocking(move || OrtEmbedder::open_model(&config, None))
        .await
        .map_err(|_| ApiError::internal())?
        .map_err(|_| {
            ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "embedding_unavailable",
                "embedding model unavailable; install the model",
            )
        })?;
    let identity = model.identity().clone();
    let model: Arc<dyn Embedder> = Arc::new(model);
    let queue = Arc::new(
        EmbeddingQueue::start(model, QueueConfig::default(), None)
            .map_err(|_| ApiError::internal())?,
    );
    let adapter = Arc::new(QueuedEmbedder::new(queue, org, identity));
    let (index, _) = Index::open(e.store.rag_path(), adapter, IndexConfig::default())
        .map_err(|_| ApiError::internal())?;
    let base = poph_agent::KnowledgeBase::new(Arc::clone(&e.store), Arc::new(index));
    base.synchronise_agent(org, agent_id)
        .await
        .map_err(|_| ApiError::internal())
}

async fn sync_notice(
    e: &ServerState,
    org: OrgId,
    agents: Vec<poph_types::AgentId>,
) -> Option<&'static str> {
    let mut fail = false;
    for agent_id in agents {
        if synchronise(e, org, agent_id).await.is_err() {
            fail = true;
        }
    }
    fail.then_some("index not updated; run reindex for the affected agents")
}
async fn group_notice(
    e: &ServerState,
    org: OrgId,
    group: KnowledgeGroupId,
) -> Option<&'static str> {
    match e.store.knowledge().agents_from_group(org, group) {
        Ok(agents) => sync_notice(e, org, agents).await,
        Err(_) => Some("index not updated; run reindex for the agent"),
    }
}
