use http::Method;

use crate::policy::Level;

use super::spec::{ArgMapping, BodyArg, Effect, HeaderArg, ShapingHints, ToolSpec, Toolset};

const AGENT_ROUTE: &str = "Agent id of the assistant. When provided, calls the agent-scoped route under `/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations`; when omitted, calls the organization-level route.";

const REDACTION_NOTE: &str = "Credential-like fields in responses (api_key, apikey, api-key, access_key, private_key, token, access_token, refresh_token, secret, secrets, password, passwd, pwd, passphrase, credential, credentials, authorization, bearer; case-insensitive, at any depth) are replaced with `[redacted]`; the `has_secret` and `secrets_filled` metadata fields remain.";

fn integration_description(base: &str) -> String {
    format!("{base} {REDACTION_NOTE}")
}

fn integration_header() -> HeaderArg {
    HeaderArg::new("if_match", "If-Match").with_description(
        "Current integration version from `channels_list` or `channel_get`, sent as the `If-Match` header.",
    )
}

fn matrix_header() -> HeaderArg {
    HeaderArg::new("if_match", "If-Match").with_description(
        "Current Matrix module `updated_at` from `matrix_get`, sent as the `If-Match` header.",
    )
}

fn integration_body() -> ArgMapping {
    ArgMapping::new().with_body_args([
        BodyArg::new("kind"),
        BodyArg::new("config_json"),
        BodyArg::new("secrets"),
        BodyArg::new("status"),
        BodyArg::new("owner_actor_id").preserve_null(),
        BodyArg::new("agent_assignment")
            .with_field("agent_id")
            .preserve_null()
            .with_description("Assistant to assign on the organization-level route: an active agent id, or null to remove the assistant; omit to keep the current assistant. Do not combine with the agent_id route selector."),
    ])
}

pub(crate) fn tools() -> Vec<ToolSpec> {
    vec![
        ToolSpec::new(
            "channels_list",
            "List channel integrations",
            integration_description("Lists the organization's channel integrations: id, assistant, owner, kind, status, connection state, version, whether a secret is stored and the names of the filled secret fields. Secret values are never returned. Pass `agent_id` to list one agent's integrations through the agent-scoped route; omit it for the organization-level route. Optional `owner_actor_id` filters channels owned by a member on the organization route. Member-controlled configuration text is fenced as untrusted data in the text block. Read-only."),
            Toolset::Channels,
            Method::GET,
            "/admin/v1/orgs/{org_id}/integrations",
            Effect::Read,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id"])
                .with_query(["owner_actor_id", "limit", "cursor"]),
        )
        .with_path_variant("agent_id", "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations")
        .with_path_variant_description(AGENT_ROUTE)
        .with_shaping(ShapingHints::pagination("cursor", "next_cursor").with_sensitive_redaction())
        .with_untrusted_fields(["configuration", "kind"]),
        ToolSpec::new(
            "channel_get",
            "Get channel integration",
            integration_description("Reads one channel integration by id: assistant, owner, kind, status, connection state, version, configuration, whether a secret is stored and the names of the filled secret fields. Secret values are never returned. Pass `agent_id` to use the agent-scoped route for that assistant; omit it for the organization-level route. Member-controlled configuration text is fenced as untrusted data in the text block. Read-only."),
            Toolset::Channels,
            Method::GET,
            "/admin/v1/orgs/{org_id}/integrations/{integration_id}",
            Effect::Read,
        )
        .with_args(ArgMapping::new().with_path(["org_id", "integration_id"]))
        .with_path_variant(
            "agent_id",
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}",
        )
        .with_path_variant_description(AGENT_ROUTE)
        .with_shaping(ShapingHints::default().with_sensitive_redaction())
        .with_untrusted_fields(["configuration", "kind"]),
        ToolSpec::new(
            "channel_create",
            "Create channel integration",
            integration_description("Creates a channel integration. `kind` is required. Pass `agent_id` to create the channel for that assistant through the agent-scoped route; omit it to create an organization-level channel, optionally owned by a member through `owner_actor_id` or assigned to an assistant through `agent_assignment`. On `whatsapp`, `config_json` accepts `evolution_instance_name` and, only on a channel without an assistant, `department_id` (an active department of the organization). Values in `secrets` are encrypted at rest and never returned; the response only reports whether a secret is stored and the names of the filled fields. Member-controlled configuration text is fenced as untrusted data in the text block. Side effect: creates the integration record and, for an explicit Evolution instance name, provisions the instance."),
            Toolset::Channels,
            Method::POST,
            "/admin/v1/orgs/{org_id}/integrations",
            Effect::Write,
        )
        .with_args(integration_body().with_path(["org_id"]))
        .with_path_variant("agent_id", "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations")
        .with_path_variant_description(AGENT_ROUTE)
        .with_shaping(ShapingHints::default().with_sensitive_redaction())
        .with_untrusted_fields(["configuration", "kind"]),
        ToolSpec::new(
            "channel_update",
            "Update channel integration",
            integration_description("Updates a channel integration: status, configuration, secrets, member owner or assistant. Send `if_match` with the current `version` from `channels_list` or `channel_get`; a stale version fails with a conflict. Pass `agent_id` to use the agent-scoped route for that assistant; omit it for the organization-level route. On the organization-level route, `owner_actor_id` accepts a member actor id or null to release the owner, and `agent_assignment` assigns an assistant id or null to remove the assistant; an update may contain only those ownership fields. Values in `secrets` are encrypted at rest and never returned. Member-controlled configuration text is fenced as untrusted data in the text block. Side effect: changes what the channel uses at runtime; changing ownership re-points conversations and cases, and changing a live WhatsApp instance name requires disconnecting first."),
            Toolset::Channels,
            Method::PATCH,
            "/admin/v1/orgs/{org_id}/integrations/{integration_id}",
            Effect::Write,
        )
        .with_args(
            integration_body()
                .with_path(["org_id", "integration_id"])
                .with_headers([integration_header()]),
        )
        .with_path_variant(
            "agent_id",
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}",
        )
        .with_path_variant_description(AGENT_ROUTE)
        .with_shaping(ShapingHints::default().with_sensitive_redaction())
        .with_untrusted_fields(["configuration", "kind"]),
        ToolSpec::new(
            "channel_delete",
            "Delete channel integration",
            "Deletes a channel integration. Destructive and cannot be undone: on WhatsApp it disconnects and deletes the Evolution instance when the instance belongs uniquely to this integration. Pass `agent_id` to use the agent-scoped route for that assistant; omit it for the organization-level route.",
            Toolset::Channels,
            Method::DELETE,
            "/admin/v1/orgs/{org_id}/integrations/{integration_id}",
            Effect::Destructive,
        )
        .with_args(ArgMapping::new().with_path(["org_id", "integration_id"]))
        .with_path_variant(
            "agent_id",
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}",
        )
        .with_path_variant_description(AGENT_ROUTE),
        ToolSpec::new(
            "whatsapp_state",
            "WhatsApp connection state",
            "Reads the live WhatsApp connection state of a WhatsApp integration from Evolution: state, connection_state, phone and inbound webhook status. Side effect: refreshes the stored connection state when Evolution answers. Pass `agent_id` to use the agent-scoped route for that assistant; omit it for the organization-level route. The instance name is member-controlled text and is fenced as untrusted data in the text block. Read-only.",
            Toolset::Channels,
            Method::GET,
            "/admin/v1/orgs/{org_id}/integrations/{integration_id}/whatsapp/state",
            Effect::Read,
        )
        .with_args(ArgMapping::new().with_path(["org_id", "integration_id"]))
        .with_path_variant(
            "agent_id",
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}/whatsapp/state",
        )
        .with_path_variant_description(AGENT_ROUTE)
        .with_untrusted_fields(["instance"]),
        ToolSpec::new(
            "whatsapp_qrcode",
            "WhatsApp pairing QR code",
            "Starts WhatsApp pairing for an integration and returns the pairing QR code as image content together with the pairing code and connection state. Pass `agent_id` to use the agent-scoped route for that assistant; omit it for the organization-level route. Send `if_match` with the integration `version`; optional `number` pairs by phone number instead of QR. External side effect: talks to Evolution and changes the instance to awaiting scan. The QR code is short-lived: scan it promptly and never store or share it. When the image is absent, oversized or not decodable, the raw payload is never returned and the short-lived warning stays in the text block with bounded metadata. Requires the Admin access level under MCP policy, stricter than the REST route, so read and write keys cannot see or call this tool.",
            Toolset::Channels,
            Method::POST,
            "/admin/v1/orgs/{org_id}/integrations/{integration_id}/whatsapp/qrcode",
            Effect::External,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id", "integration_id"])
                .with_body(["number"])
                .with_headers([integration_header()]),
        )
        .with_path_variant(
            "agent_id",
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}/whatsapp/qrcode",
        )
        .with_path_variant_description(AGENT_ROUTE)
        .with_min_level(Level::Admin)
        .with_shaping(
            ShapingHints::default()
                .with_image_field("qrcode.base64")
                .with_image_note("Short-lived WhatsApp pairing QR code: scan it now in WhatsApp and do not store or share this image."),
        )
        .with_untrusted_fields(["instance"]),
        ToolSpec::new(
            "whatsapp_disconnect",
            "Disconnect WhatsApp",
            "Disconnects the Evolution instance of a WhatsApp integration and stores the connection state as disconnected. Pass `agent_id` to use the agent-scoped route for that assistant; omit it for the organization-level route. Send `if_match` with the integration `version`. External and destructive side effect: customers stop reaching this channel until it is paired again, and the action requires confirmation when the organization confirms external actions. The instance name is member-controlled text and is fenced as untrusted data in the text block.",
            Toolset::Channels,
            Method::POST,
            "/admin/v1/orgs/{org_id}/integrations/{integration_id}/whatsapp/disconnect",
            Effect::External,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id", "integration_id"])
                .with_headers([integration_header()]),
        )
        .with_path_variant(
            "agent_id",
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}/whatsapp/disconnect",
        )
        .with_path_variant_description(AGENT_ROUTE)
        .with_destructive_hint()
        .with_untrusted_fields(["instance"]),
        ToolSpec::new(
            "matrix_get",
            "Get Matrix module state",
            "Reads the Matrix module state for the organization: enabled, backfill cutoff, `updated_at` (the value for `if_match`), backlog, pending failures and whether this instance connects to Synapse. Read-only.",
            Toolset::Channels,
            Method::GET,
            "/admin/v1/orgs/{org_id}/matrix",
            Effect::Read,
        )
        .with_args(ArgMapping::new().with_path(["org_id"]))
        .with_untrusted_fields(["last_failure"]),
        ToolSpec::new(
            "matrix_update",
            "Update Matrix module state",
            "Enables or disables the Matrix mirror module for the organization. Send `enabled` and `if_match` with the `updated_at` from `matrix_get`; a stale value fails with a conflict. Side effect: enabling records the backfill cutoff and starts mirroring after it; disabling stops mirroring new messages.",
            Toolset::Channels,
            Method::PUT,
            "/admin/v1/orgs/{org_id}/matrix",
            Effect::Write,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id"])
                .with_body(["enabled"])
                .with_headers([matrix_header()]),
        )
        .with_untrusted_fields(["last_failure"]),
        ToolSpec::new(
            "matrix_spaces_list",
            "List Matrix department spaces",
            "Lists the Matrix spaces created or linked for the organization's departments: department, room id, alias, origin and timestamps. Read-only.",
            Toolset::Channels,
            Method::GET,
            "/admin/v1/orgs/{org_id}/matrix/spaces",
            Effect::Read,
        )
        .with_args(ArgMapping::new().with_path(["org_id"]))
        .with_untrusted_fields(["department_name", "alias"]),
        ToolSpec::new(
            "matrix_space_enable",
            "Enable Matrix department space",
            "Creates the Matrix space for a department (`department_id`) from its department alias, or links an existing Element space passed in `space` (`!room` id or `#alias`). Side effect: writes the space and the department marker to Synapse and stores the space for the department; requires the Matrix module to be configured in this instance.",
            Toolset::Channels,
            Method::PUT,
            "/admin/v1/orgs/{org_id}/matrix/spaces",
            Effect::Write,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id"])
                .with_body(["department_id", "space"]),
        )
        .with_untrusted_fields(["department_name", "alias"]),
        ToolSpec::new(
            "matrix_space_disable",
            "Disable Matrix department space",
            "Disables and removes the stored Matrix space of a department (`department_id`), unregistering the department's rooms from that space. Destructive: rooms stop being grouped under the department space; Element rooms themselves are not deleted.",
            Toolset::Channels,
            Method::DELETE,
            "/admin/v1/orgs/{org_id}/matrix/spaces/{department_id}",
            Effect::Destructive,
        )
        .with_args(ArgMapping::new().with_path(["org_id", "department_id"])),
    ]
}
