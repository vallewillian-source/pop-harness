pub type Exclusion = (&'static str, &'static str, &'static str);

pub const EXCLUSIONS: [Exclusion; 70] = [
    (
        "POST",
        "/admin/v1/orgs/example",
        "The example organization is created from the Console first-run flow, not exposed as a tool",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/mcp",
        "MCP settings configure the MCP surface itself and are managed in the Console, not exposed as a tool",
    ),
    (
        "PUT",
        "/admin/v1/orgs/{org_id}/mcp",
        "MCP settings configure the MCP surface itself and are managed in the Console, not exposed as a tool",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/mcp/activity",
        "MCP activity is an audit view in the Console, not an operator action exposed as a tool",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/notifications/events/{seq}",
        "Web Push notification decision route used by the browser and desktop shell",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/push/key",
        "Web Push public key route for browser subscriptions",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/push/subscriptions",
        "Web Push subscription registration route bound to browser devices",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/push/subscriptions/lookup",
        "Web Push subscription lookup route bound to browser devices",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/push/subscriptions/remove",
        "Web Push subscription removal route bound to browser devices",
    ),
    (
        "DELETE",
        "/admin/v1/orgs/{org_id}/push/subscriptions/{subscription_id}",
        "Web Push subscription unregistration route bound to browser devices",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/push/test",
        "Web Push test notification route bound to browser devices",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/agents/{agent_id}/site-conversations",
        "End-customer website channel ingress is not an operator capability",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/site-conversations/{id}/messages",
        "End-customer website channel ingress is not an operator capability",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/site-conversations/{id}/messages",
        "End-customer website channel ingress is not an operator capability",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/site-conversations/{id}/turns/{turn_id}",
        "End-customer website channel ingress is not an operator capability",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/site-conversations/{id}/events",
        "End-customer website channel ingress is not an operator capability",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/site-conversations/{id}/events/stream",
        "End-customer website channel ingress streaming is not an operator capability",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/site-conversations/{id}/turns/{turn_id}/cancel",
        "End-customer website channel ingress is not an operator capability",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/agents/{agent_id}/adapter-conversations",
        "End-customer adapter channel ingress is not an operator capability",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/adapter-conversations/{id}",
        "End-customer adapter channel ingress is not an operator capability",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/adapter-conversations/{id}/messages",
        "End-customer adapter channel ingress is not an operator capability",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/adapter-conversations/{id}/messages",
        "End-customer adapter channel ingress is not an operator capability",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/adapter-conversations/{id}/turns",
        "End-customer adapter channel ingress is not an operator capability",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/adapter-conversations/{id}/turns/{turn_id}",
        "End-customer adapter channel ingress is not an operator capability",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/adapter-conversations/{id}/turns/{turn_id}/cancel",
        "End-customer adapter channel ingress is not an operator capability",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/adapter-conversations/{id}/events",
        "End-customer adapter channel ingress is not an operator capability",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/agents/{agent_id}/adapter-conversations/{id}/events",
        "End-customer adapter channel ingress is not an operator capability",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/assistant/threads",
        "The MCP client already is an assistant; chaining two models incurs paid calls",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/assistant/threads",
        "The MCP client already is an assistant; chaining two models incurs paid calls",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}",
        "The MCP client already is an assistant; chaining two models incurs paid calls",
    ),
    (
        "PATCH",
        "/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}",
        "The MCP client already is an assistant; chaining two models incurs paid calls",
    ),
    (
        "DELETE",
        "/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}",
        "The MCP client already is an assistant; chaining two models incurs paid calls",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}/messages",
        "The MCP client already is an assistant; chaining two models incurs paid calls",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/assistant/turns/{turn_id}/cancel",
        "The MCP client already is an assistant; chaining two models incurs paid calls",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/assistant/turns/{turn_id}/ui-results",
        "The MCP client already is an assistant; chaining two models incurs paid calls",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}/tray",
        "The MCP client already is an assistant; chaining two models incurs paid calls",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}/tray",
        "The MCP client already is an assistant; chaining two models incurs paid calls",
    ),
    (
        "DELETE",
        "/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}/tray/{item_id}",
        "The MCP client already is an assistant; chaining two models incurs paid calls",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}/tray/approve",
        "The MCP client already is an assistant; chaining two models incurs paid calls",
    ),
    (
        "POST",
        "/v1/internal/actors/offboard",
        "Service-scoped internal route is not an operator capability",
    ),
    (
        "GET",
        "/v1/internal/calendars/context/{case_id}",
        "Service-scoped internal route is not an operator capability",
    ),
    (
        "GET",
        "/v1/internal/calendars/agents",
        "Service-scoped internal route is not an operator capability",
    ),
    (
        "POST",
        "/webhook/evolution/{org_id}/{instance}",
        "Channel provider webhook is machine ingress, not an operator capability",
    ),
    (
        "GET",
        "/healthz",
        "Health is folded into the instance_status tool",
    ),
    (
        "GET",
        "/metrics",
        "Prometheus metrics are an operations surface outside the admin API",
    ),
    (
        "GET",
        "/openapi.json",
        "The OpenAPI document is static contract metadata, not an operator action",
    ),
    (
        "GET",
        "/admin/v1/openapi.json",
        "The OpenAPI document is static contract metadata, not an operator action",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/backup",
        "Org backup export is bulk exfiltration and must not pass through a model",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/backup/import",
        "Org backup import is a destructive overwrite and must not pass through a model",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/tokens",
        "A token secret must never pass through a model; MCP keys are created in the Console or CLI",
    ),
    ("GET", "/admin/v1/orgs/{org_id}/contacts", "personal data"),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/contacts/sources",
        "personal data",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/contacts/{contact_id}",
        "personal data",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/contacts/sync",
        "personal data",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/contacts/{contact_id}/channels",
        "personal data",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/contacts/{contact_id}/conversations",
        "personal data",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/contacts/{contact_id}/refresh",
        "personal data",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/contacts/{contact_id}/avatar",
        "personal data",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/active-contact/targets",
        "personal data",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/active-contact/check",
        "personal data",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/active-contact",
        "personal data",
    ),
    (
        "GET",
        "/admin/v1/instance/model",
        "Instance model settings carry a provider key and are managed in the Console, not exposed as a tool",
    ),
    (
        "PUT",
        "/admin/v1/instance/model",
        "Instance model settings carry a provider key and are managed in the Console, not exposed as a tool",
    ),
    (
        "POST",
        "/admin/v1/instance/model/test",
        "The provider test sends the provider key and is managed in the Console, not exposed as a tool",
    ),
    (
        "GET",
        "/admin/v1/instance/update",
        "The release update state is an installation notice for administrators and is not exposed as a tool",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}/fields",
        "Document variable fields are edited in the Console modal and frozen by flow publication, not exposed as a tool",
    ),
    (
        "PUT",
        "/admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}/fields",
        "Document variable fields are edited in the Console modal and frozen by flow publication, not exposed as a tool",
    ),
    (
        "POST",
        "/admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}/fields/preview",
        "The field preview is a Console editor action, not exposed as a tool",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/documents",
        "The document list feeds the POP Flow document picker and is not exposed as a tool",
    ),
    (
        "GET",
        "/admin/v1/orgs/{org_id}/documents/{file_id}",
        "The document list feeds the POP Flow document picker and is not exposed as a tool",
    ),
];

pub fn is_excluded(method: &str, path: &str) -> Option<&'static str> {
    let method = method.to_ascii_uppercase();
    EXCLUSIONS
        .iter()
        .find(|(excluded_method, excluded_path, _)| {
            *excluded_method == method && *excluded_path == path
        })
        .map(|(_, _, reason)| *reason)
}

pub fn count() -> usize {
    EXCLUSIONS.len()
}

pub fn is_folded(method: &str, path: &str) -> bool {
    method.eq_ignore_ascii_case("GET") && path == "/healthz"
}
