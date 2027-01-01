use super::orgs::OrgPath;
use crate::{auth::Identity, error::id_from_url as parse_path_id, state::ServerState};
use axum::{
    Json,
    extract::{Path, State},
};
use poph_types::OrgId;
use serde::Serialize;
use utoipa::ToSchema;

#[doc = " Instance capabilities an org can rely on, without any secret or address of the instance."]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct CapabilitiesJson {
    #[doc = " State of the instance `[llm]` configuration."]
    pub llm: LlmCapabilityJson,
    #[doc = " State of the knowledge search of the turn engine."]
    pub search: SearchCapabilityJson,
    #[doc = " State of the native handoff tool of the turn engine."]
    pub handoff: HandoffCapabilityJson,
    #[doc = " State of the contacts feature of the instance."]
    pub contacts: ContactsCapabilityJson,
    #[doc = " State of the active contact routes of the instance."]
    pub active_contact: ActiveContactCapabilityJson,
}

#[doc = " State of the instance `[llm]` configuration."]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct LlmCapabilityJson {
    #[doc = " True when the instance resolved its LLM provider key and built the turn engine at startup."]
    pub configured: bool,
    #[doc = " The model of the instance `[llm]` section."]
    pub default_model: String,
}

#[doc = " State of the knowledge search of the turn engine."]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SearchCapabilityJson {
    #[doc = " True when the turn engine has the knowledge base."]
    pub ready: bool,
}

#[doc = " State of the native handoff tool of the turn engine."]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct HandoffCapabilityJson {
    #[doc = " True when the turn engine is built. The engine registers the `transferir` tool unconditionally next to the closing tool whenever it exists, so this flag does not depend on any per-agent setting."]
    pub native_tool: bool,
}

#[doc = " State of the contacts feature of the instance."]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ContactsCapabilityJson {
    #[doc = " True when the instance serves the contacts read and synchronization API."]
    pub available: bool,
}

#[doc = " State of the active contact routes of the instance."]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ActiveContactCapabilityJson {
    #[doc = " True when the instance serves the active contact routes."]
    pub available: bool,
}

impl CapabilitiesJson {
    fn from_state(state: &ServerState) -> Self {
        let engine = state.engine.as_ref();
        let endpoint_configured = state.config.llm.endpoint_configured();
        Self {
            llm: LlmCapabilityJson {
                configured: engine.is_some() && endpoint_configured,
                default_model: if endpoint_configured {
                    state.config.llm.model.clone()
                } else {
                    String::new()
                },
            },
            search: SearchCapabilityJson {
                ready: engine.is_some_and(|engine| engine.knowledge_search_enabled()),
            },
            handoff: HandoffCapabilityJson {
                native_tool: engine.is_some(),
            },
            contacts: ContactsCapabilityJson { available: true },
            active_contact: ActiveContactCapabilityJson { available: true },
        }
    }
}

#[doc = " `GET /admin/v1/orgs/{org_id}/capabilities` — the capabilities of the instance for this organization, without any secret or address. `llm.configured` is true when the instance resolved its LLM provider key and built the turn engine at startup. `handoff.native_tool` mirrors the engine being built: the engine registers the `transferir` tool unconditionally next to the closing tool whenever it exists."]
#[utoipa::path(operation_id = "org_capabilities", get, path = "/admin/v1/orgs/{org_id}/capabilities", tag = "operation", params(("org_id" = String, Path)), security(("bearer" = [])), responses((status = 200, description = "Instance capabilities for this organization", body = CapabilitiesJson)))]
pub async fn show(
    State(state): State<ServerState>,
    ident: Identity,
    Path(path): Path<OrgPath>,
) -> Result<Json<CapabilitiesJson>, crate::error::ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    ident.require_org(org)?;
    Ok(Json(CapabilitiesJson::from_state(&state)))
}

#[cfg(test)]
mod tests {
    use super::CapabilitiesJson;
    use serde_json::json;

    #[test]
    fn body_publishes_exactly_the_six_fields() {
        let body = CapabilitiesJson {
            llm: super::LlmCapabilityJson {
                configured: true,
                default_model: "deepseek/deepseek-v4.1-flash".to_owned(),
            },
            search: super::SearchCapabilityJson { ready: true },
            handoff: super::HandoffCapabilityJson { native_tool: true },
            contacts: super::ContactsCapabilityJson { available: true },
            active_contact: super::ActiveContactCapabilityJson { available: true },
        };
        let value = serde_json::to_value(&body).expect("json");
        assert_eq!(
            value,
            json!({
                "llm": { "configured": true, "default_model": "deepseek/deepseek-v4.1-flash" },
                "search": { "ready": true },
                "handoff": { "native_tool": true },
                "contacts": { "available": true },
                "active_contact": { "available": true }
            })
        );
    }
}
