use std::collections::{BTreeSet, HashMap};

use axum::Json;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use poph_mcp::catalogue::Catalogue;
use poph_mcp::catalogue::spec::{Effect, Toolset};
use poph_store::{AuditEntry, ExternalActions, NewOrgMcpSettings, OrgMcpSettings, StoreError};
use poph_types::{AdminTokenId, DomainError, OrgId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use super::orgs::OrgPath;
use super::pagination::{ListJson, PageQuery, next_cursor};
use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

#[doc = " Toolset row of the MCP settings, with counts and flags from the live catalogue."]
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct McpToolsetJson {
    #[doc = " Toolset id."]
    pub id: String,
    #[doc = " Whether the toolset is enabled for the organization."]
    pub enabled: bool,
    #[doc = " Whether write tools of the toolset are enabled for the organization."]
    pub writes: bool,
    #[doc = " Number of tools in the toolset."]
    pub tools: u32,
    #[doc = " Number of read-only tools in the toolset."]
    pub read_tools: u32,
    #[doc = " Number of write, destructive and external tools in the toolset."]
    pub write_tools: u32,
    #[doc = " Flags computed from the toolset catalogue: `external`, `ai_cost`, `destructive`."]
    pub flags: Vec<String>,
}

#[doc = " Rate and upload limits in effect for MCP."]
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct McpLimitsJson {
    #[doc = " All calls per minute per actor and organization."]
    pub rate_per_minute: u32,
    #[doc = " Write calls per minute per actor and organization."]
    pub write_rate_per_minute: u32,
    #[doc = " Largest upload accepted by an MCP tool, in bytes."]
    pub max_upload_bytes: u64,
}

#[doc = " MCP settings of the organization."]
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct McpSettingsJson {
    #[doc = " Whether MCP is enabled for the organization."]
    pub enabled: bool,
    #[doc = " Toolsets with counts and flags from the live catalogue."]
    pub toolsets: Vec<McpToolsetJson>,
    #[doc = " External action policy: `confirm_when_supported`, `always_confirm` or `off`."]
    pub external_actions: String,
    #[doc = " MCP endpoint URL of the instance."]
    pub endpoint_url: String,
    #[doc = " Supported MCP protocol versions, preferred first."]
    pub protocol_versions: Vec<String>,
    #[doc = " Harness server version."]
    pub server_version: String,
    #[doc = " Rate and upload limits."]
    pub limits: McpLimitsJson,
    #[doc = " Optimistic concurrency version; `0` when the organization has no stored settings."]
    pub version: u64,
    #[doc = " Whether the MCP endpoint is enabled on the instance (`[mcp] enabled`)."]
    pub instance_enabled: bool,
}

#[doc = " Toolset selection entry."]
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct McpToolsetInput {
    #[doc = " Toolset id."]
    pub id: String,
    #[doc = " Whether the toolset is enabled; defaults to true."]
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    #[doc = " Whether write tools of the toolset are allowed; defaults to the toolset default."]
    #[serde(default)]
    pub writes: Option<bool>,
}

fn enabled_by_default() -> bool {
    true
}

fn deserialize_toolsets<'de, D>(deserializer: D) -> Result<Vec<McpToolsetInput>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Raw {
        Id(String),
        Entry(McpToolsetInput),
    }

    let raw = Vec::<Raw>::deserialize(deserializer)?;
    Ok(raw
        .into_iter()
        .map(|item| match item {
            Raw::Id(id) => McpToolsetInput {
                id,
                enabled: true,
                writes: None,
            },
            Raw::Entry(entry) => entry,
        })
        .collect())
}

#[doc = " MCP settings update body."]
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct UpdateMcpSettings {
    #[doc = " Whether MCP is enabled for the organization."]
    pub enabled: bool,
    #[doc = " Toolset entries (`{id, enabled, writes}`) or bare toolset ids (enabled)."]
    #[serde(deserialize_with = "deserialize_toolsets")]
    #[schema(value_type = Vec<McpToolsetInput>)]
    pub toolsets: Vec<McpToolsetInput>,
    #[doc = " External action policy: `confirm_when_supported`, `always_confirm` or `off`."]
    pub external_actions: String,
    #[doc = " Version read before; `0` when the settings were never saved. A different version answers `409`."]
    pub version: u64,
}

#[doc = " Row of the MCP activity list."]
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct McpActivityJson {
    #[doc = " Audit row id."]
    pub id: String,
    #[doc = " Action recorded in the audit row."]
    pub action: String,
    #[doc = " Entity recorded in the audit row."]
    pub entity: String,
    #[doc = " Entity id recorded in the audit row."]
    pub entity_id: Option<String>,
    #[doc = " Tool name for an `mcp.tool_call` row; `null` for handler rows."]
    pub tool: Option<String>,
    #[doc = " Actor id (token id, `global:<label>` or `user:<subject>`)."]
    pub actor_id: Option<String>,
    #[doc = " Actor kind (`admin_token` or `human`)."]
    pub actor_kind: String,
    #[doc = " Token label when the actor is an administrative token; never the secret."]
    pub key_label: Option<String>,
    #[doc = " Tool call outcome when recorded."]
    pub outcome: Option<String>,
    #[doc = " HTTP status of the inner API call when recorded."]
    pub http_status: Option<u16>,
    #[doc = " Duration of the tool call in milliseconds when recorded."]
    pub duration_ms: Option<u64>,
    #[doc = " Time of the row in milliseconds since the Unix epoch."]
    pub created_at: i64,
}

fn upload_limit(state: &ServerState) -> u64 {
    let media = state.config.media.max_file_bytes;
    let mcp = u64::try_from(state.config.mcp.max_upload_bytes).unwrap_or(u64::MAX);
    mcp.min(media)
}

fn toolset_entries(
    catalogue: &Catalogue,
    enabled: &BTreeSet<Toolset>,
    writes: &BTreeSet<Toolset>,
) -> Vec<McpToolsetJson> {
    Toolset::ALL
        .into_iter()
        .map(|toolset| {
            let mut tools = 0_u32;
            let mut read_tools = 0_u32;
            let mut write_tools = 0_u32;
            let mut external = false;
            let mut destructive = false;
            for spec in catalogue.specs().filter(|spec| spec.toolset == toolset) {
                tools = tools.saturating_add(1);
                if spec.effect.is_read() {
                    read_tools = read_tools.saturating_add(1);
                } else {
                    write_tools = write_tools.saturating_add(1);
                }
                match spec.effect {
                    Effect::External => external = true,
                    Effect::Destructive => destructive = true,
                    Effect::Read | Effect::Write => {}
                }
            }
            let mut flags = Vec::new();
            if external {
                flags.push("external".to_owned());
            }
            if toolset == Toolset::AgentTesting {
                flags.push("ai_cost".to_owned());
            }
            if destructive {
                flags.push("destructive".to_owned());
            }
            McpToolsetJson {
                id: toolset.id().to_owned(),
                enabled: enabled.contains(&toolset),
                writes: writes.contains(&toolset),
                tools,
                read_tools,
                write_tools,
                flags,
            }
        })
        .collect()
}

fn settings_json(
    state: &ServerState,
    headers: &HeaderMap,
    row: Option<&OrgMcpSettings>,
) -> Result<McpSettingsJson, ApiError> {
    let catalogue = crate::mcp::build_catalogue(state).map_err(|error| {
        tracing::error!(%error, "could not build the catalogue for the MCP settings");
        ApiError::internal()
    })?;
    let view = crate::mcp::settings::view_for_row(row);
    let base = crate::mcp::auth::request_base(&state.config.mcp, headers);
    Ok(McpSettingsJson {
        enabled: view.enabled,
        toolsets: toolset_entries(&catalogue, &view.toolsets, &view.write_toolsets),
        external_actions: row
            .map(|row| row.external_actions.as_text().to_owned())
            .unwrap_or_else(|| ExternalActions::default().as_text().to_owned()),
        endpoint_url: format!("{base}/mcp"),
        protocol_versions: poph_mcp::server::supported_protocol_versions(),
        server_version: crate::VERSION.to_owned(),
        limits: McpLimitsJson {
            rate_per_minute: state.config.mcp.rate_limit_per_minute,
            write_rate_per_minute: state.config.mcp.write_rate_limit_per_minute,
            max_upload_bytes: upload_limit(state),
        },
        version: row.map(|row| row.version).unwrap_or(0),
        instance_enabled: state.config.mcp.enabled,
    })
}

#[doc = " `GET /admin/v1/orgs/{org_id}/mcp`."]
#[utoipa::path(
    get,
    path = "/admin/v1/orgs/{org_id}/mcp",
    tag = "mcp",
    operation_id = "mcp_settings_show",
    security(("bearer" = [])),
    params(("org_id" = String, Path, description = "Org id")),
    responses(
        (status = 200, description = "MCP settings of the organization", body = McpSettingsJson),
        (status = 403, description = "Org of another token", body = crate::error::ErrorResponse),
        (status = 404, description = "Org not found", body = crate::error::ErrorResponse)
    )
)]
pub async fn show(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
    headers: HeaderMap,
) -> Result<Json<McpSettingsJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_org(org)?;
    state.store.orgs().get(org)?;
    let row = state.store.mcp_settings().get(org)?;
    Ok(Json(settings_json(&state, &headers, row.as_ref())?))
}

#[doc = " `PUT /admin/v1/orgs/{org_id}/mcp`."]
#[utoipa::path(
    put,
    path = "/admin/v1/orgs/{org_id}/mcp",
    tag = "mcp",
    operation_id = "mcp_settings_update",
    security(("bearer" = [])),
    params(("org_id" = String, Path, description = "Org id")),
    request_body = UpdateMcpSettings,
    responses(
        (status = 200, description = "MCP settings saved", body = McpSettingsJson),
        (status = 400, description = "Invalid body, toolset id, write setting or external action policy", body = crate::error::ErrorResponse),
        (status = 403, description = "Org of another token or insufficient level", body = crate::error::ErrorResponse),
        (status = 404, description = "Org not found", body = crate::error::ErrorResponse),
        (status = 409, description = "Settings changed since the read", body = crate::error::ErrorResponse)
    )
)]
pub async fn update(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
    headers: HeaderMap,
    body: Result<Json<UpdateMcpSettings>, JsonRejection>,
) -> Result<Json<McpSettingsJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_org(org)?;
    let Json(body) = body.map_err(|rejection| {
        ApiError::invalid(format!(
            "invalid MCP settings JSON body: {}",
            rejection.body_text()
        ))
    })?;
    let external_actions =
        ExternalActions::from_text(body.external_actions.trim()).ok_or_else(|| {
            ApiError::validation(
                "external_actions",
                format!(
                    "`{}` is not valid; use confirm_when_supported, always_confirm or off",
                    body.external_actions
                ),
            )
        })?;
    let mut selected = BTreeSet::new();
    let mut writes = BTreeSet::new();
    for entry in &body.toolsets {
        let Some(toolset) = Toolset::from_id(entry.id.trim()) else {
            return Err(ApiError::validation(
                "toolsets",
                format!("unknown toolset id `{}`", entry.id),
            ));
        };
        if !entry.enabled {
            if entry.writes == Some(true) {
                return Err(ApiError::invalid(format!(
                    "toolset `{}` cannot allow writes while it is disabled",
                    toolset.id()
                )));
            }
            continue;
        }
        selected.insert(toolset);
        if entry
            .writes
            .unwrap_or_else(|| toolset.default_writes_enabled())
        {
            writes.insert(toolset);
        }
    }
    let entries: Vec<Value> = Toolset::ALL
        .iter()
        .map(|toolset| {
            json!({
                "id": toolset.id(),
                "enabled": selected.contains(toolset),
                "writes": writes.contains(toolset),
            })
        })
        .collect();
    let toolsets_json = serde_json::to_string(&entries).map_err(|_| ApiError::internal())?;
    let saved = match state.store.mcp_settings().upsert(
        org,
        NewOrgMcpSettings {
            enabled: body.enabled,
            toolsets_json,
            external_actions,
        },
        body.version,
    ) {
        Ok(saved) => saved,
        Err(StoreError::Domain(DomainError::VersionConflict {
            expected, current, ..
        })) => {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "version_conflict",
                "the MCP settings changed since the read",
            )
            .with_details(json!({
                "expected_version": expected,
                "current_version": current,
            })));
        }
        Err(other) => return Err(other.into()),
    };
    state.invalidate_mcp_settings(org);
    super::audit::register(
        &state,
        &identity,
        Some(org),
        "update",
        "mcp_settings",
        org.to_string(),
    )?;
    Ok(Json(settings_json(&state, &headers, Some(&saved))?))
}

fn key_label(
    state: &ServerState,
    org: OrgId,
    actor_kind: &str,
    actor_id: Option<&str>,
    cache: &mut HashMap<AdminTokenId, Option<String>>,
) -> Option<String> {
    if actor_kind != "admin_token" {
        return None;
    }
    let text = actor_id?;
    if let Some(label) = text.strip_prefix("global:") {
        return Some(label.to_owned());
    }
    let id = text.parse::<AdminTokenId>().ok()?;
    cache
        .entry(id)
        .or_insert_with(|| {
            state
                .store
                .tokens()
                .by_id(id)
                .ok()
                .flatten()
                .filter(|token| token.org_id == Some(org))
                .map(|token| token.label)
        })
        .clone()
}

fn activity_json(
    state: &ServerState,
    org: OrgId,
    row: &AuditEntry,
    labels: &mut HashMap<AdminTokenId, Option<String>>,
) -> McpActivityJson {
    let detail: Value = serde_json::from_str(&row.detail_json).unwrap_or(Value::Null);
    let outcome = detail
        .get("outcome")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let http_status = detail
        .get("http_status")
        .and_then(Value::as_u64)
        .and_then(|value| u16::try_from(value).ok());
    let duration_ms = detail.get("duration_ms").and_then(Value::as_u64);
    let tool = (row.action == "mcp.tool_call")
        .then(|| row.entity_id.clone())
        .flatten();
    McpActivityJson {
        id: row.id.to_string(),
        action: row.action.clone(),
        entity: row.entity.clone(),
        entity_id: row.entity_id.clone(),
        tool,
        actor_id: row.actor_id.clone(),
        actor_kind: row.actor_kind.clone(),
        key_label: key_label(state, org, &row.actor_kind, row.actor_id.as_deref(), labels),
        outcome,
        http_status,
        duration_ms,
        created_at: row.created_at,
    }
}

#[doc = " `GET /admin/v1/orgs/{org_id}/mcp/activity`."]
#[utoipa::path(
    get,
    path = "/admin/v1/orgs/{org_id}/mcp/activity",
    tag = "mcp",
    operation_id = "mcp_settings_activity",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path, description = "Org id"),
        ("limit" = Option<u32>, Query, description = "Records per page (1 to 200, default 50)"),
        ("cursor" = Option<String>, Query, description = "Last audit id of the previous page")
    ),
    responses(
        (status = 200, description = "Audit rows with via=mcp of the organization", body = ListJson<McpActivityJson>),
        (status = 400, description = "Invalid pagination parameters", body = crate::error::ErrorResponse),
        (status = 403, description = "Org of another token or insufficient level", body = crate::error::ErrorResponse)
    )
)]
pub async fn activity(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
    query: Result<Query<PageQuery>, QueryRejection>,
) -> Result<Json<ListJson<McpActivityJson>>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_org(org)?;
    let Query(query) = query.map_err(|_| ApiError::invalid("invalid pagination parameters"))?;
    let page = query.page()?;
    let rows = state.store.audit().list_via(org, "mcp", page)?;
    let mut labels = HashMap::new();
    let items: Vec<McpActivityJson> = rows
        .iter()
        .map(|row| activity_json(&state, org, row, &mut labels))
        .collect();
    let next_cursor = next_cursor(&items, page.limit, |item| item.id.clone());
    Ok(Json(ListJson { items, next_cursor }))
}
