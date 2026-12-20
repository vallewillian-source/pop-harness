use http::Method;

use super::spec::{ArgMapping, Effect, ToolSpec, Toolset};

pub(crate) fn tools() -> Vec<ToolSpec> {
    vec![
        ToolSpec::new(
            "access_keys_list",
            "List access keys",
            "Lists API and MCP access keys of the organization with label, status, level and audience. Never returns the secret or its hash. Requires an admin level.",
            Toolset::Access,
            Method::GET,
            "/admin/v1/orgs/{org_id}/tokens",
            Effect::Read,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id"])
                .with_query(["limit", "cursor", "audience"]),
        )
        .with_concise_fields(["org_id", "created_at", "revoked_at"]),
        ToolSpec::new(
            "access_key_get",
            "Get access key",
            "Reads one API or MCP access key by id: label, status, level and audience. Never returns the secret or its hash. Requires an admin level.",
            Toolset::Access,
            Method::GET,
            "/admin/v1/orgs/{org_id}/tokens/{token_id}",
            Effect::Read,
        )
        .with_args(ArgMapping::new().with_path(["org_id", "token_id"]))
        .with_concise_fields(["org_id", "created_at", "revoked_at"]),
        ToolSpec::new(
            "access_key_revoke",
            "Revoke access key",
            "Revokes an access key of the organization by id; the key stops authenticating immediately. Requires an admin level.",
            Toolset::Access,
            Method::DELETE,
            "/admin/v1/orgs/{org_id}/tokens/{token_id}",
            Effect::Destructive,
        )
        .with_args(ArgMapping::new().with_path(["org_id", "token_id"])),
    ]
}
