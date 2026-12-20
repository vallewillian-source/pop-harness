use std::future::Future;

use poph_mcp::server::{ToolAudit, ToolCallEvent};
use poph_store::NewAuditEntry;
use poph_types::OrgId;
use serde_json::json;

use crate::state::ServerState;

pub const MCP_VIA: &str = "mcp";

tokio::task_local! {
    static AUDIT_VIA: String;
}

pub fn inherited_via() -> Option<String> {
    AUDIT_VIA.try_with(|via| via.clone()).ok()
}

pub async fn with_audit_via<F: Future>(future: F) -> F::Output {
    AUDIT_VIA.scope(MCP_VIA.to_owned(), future).await
}

pub struct AuditEvent<'a> {
    pub tool: &'a str,
    pub actor_id: &'a str,
    pub actor_kind: &'a str,
    pub org_id: Option<&'a str>,
    pub client_name: Option<&'a str>,
    pub client_version: Option<&'a str>,
    pub outcome: &'a str,
    pub http_status: Option<u16>,
    pub duration_ms: u64,
}

fn detail(event: &AuditEvent<'_>) -> String {
    let client = event.client_name.map(|name| {
        json!({
            "name": name,
            "version": event.client_version.unwrap_or_default(),
        })
    });
    json!({
        "client": client,
        "outcome": event.outcome,
        "http_status": event.http_status,
        "duration_ms": event.duration_ms,
    })
    .to_string()
}

pub fn record_tool_call(state: &ServerState, event: &AuditEvent<'_>) {
    let org = event.org_id.and_then(|text| text.parse::<OrgId>().ok());
    let entry = NewAuditEntry {
        actor_kind: event.actor_kind.to_owned(),
        actor_id: (!event.actor_id.is_empty()).then(|| event.actor_id.to_owned()),
        action: "mcp.tool_call".to_owned(),
        entity: "mcp_tool".to_owned(),
        entity_id: Some(event.tool.to_owned()),
        detail_json: detail(event),
    };
    if let Err(error) = state
        .store
        .audit()
        .register_via(org, entry, Some(MCP_VIA.to_owned()))
    {
        tracing::error!(error = %error, "could not record the MCP tool call audit");
    }
}

pub struct McpAudit {
    state: ServerState,
}

impl McpAudit {
    pub fn new(state: ServerState) -> Self {
        Self { state }
    }
}

impl ToolAudit for McpAudit {
    fn record(&self, event: &ToolCallEvent) {
        record_tool_call(
            &self.state,
            &AuditEvent {
                tool: &event.tool,
                actor_id: &event.actor_id,
                actor_kind: &event.actor_kind,
                org_id: event.org_id.as_deref(),
                client_name: event.client_name.as_deref(),
                client_version: event.client_version.as_deref(),
                outcome: event.outcome,
                http_status: event.http_status,
                duration_ms: event.duration_ms,
            },
        );
    }
}
