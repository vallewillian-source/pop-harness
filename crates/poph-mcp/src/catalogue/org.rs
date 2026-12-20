use http::Method;

use super::spec::{ArgMapping, Effect, ToolSpec, Toolset};

pub(crate) fn tools() -> Vec<ToolSpec> {
    vec![
        ToolSpec::new(
            "instance_status",
            "Instance status",
            "Reads the instance health: status, version, uptime, database schema versions and cluster identity. Requires no organization argument.",
            Toolset::Org,
            Method::GET,
            "/healthz",
            Effect::Read,
        ),
        ToolSpec::new(
            "org_get",
            "Get organization",
            "Reads one organization by id: name, slug, status, configuration, version, active agent count, instance capabilities and UI configuration.",
            Toolset::Org,
            Method::GET,
            "/admin/v1/orgs/{org_id}",
            Effect::Read,
        )
        .with_args(ArgMapping::new().with_path(["org_id"]))
        .with_folded_read("/admin/v1/orgs/{org_id}/capabilities", "capabilities")
        .with_folded_read("/admin/v1/ui-config", "ui_config")
        .with_concise_fields(["ui_config"]),
        ToolSpec::new(
            "org_update",
            "Update organization",
            "Updates an organization: name, status, configuration or external tenant identifier. Requires the organization's current version (from org_get) in `version`; an outdated version is rejected.",
            Toolset::Org,
            Method::PATCH,
            "/admin/v1/orgs/{org_id}",
            Effect::Write,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id"])
                .with_body(["name", "status", "config", "external_tenant_id"])
                .with_if_match("version"),
        ),
        ToolSpec::new(
            "channel_manifests_list",
            "List channel manifests",
            "Lists the integration plugin manifests declared on the instance with kind, name, version and status.",
            Toolset::Org,
            Method::GET,
            "/admin/v1/orgs/{org_id}/manifests",
            Effect::Read,
        )
        .with_args(ArgMapping::new().with_path(["org_id"])),
        ToolSpec::new(
            "channel_manifest_get",
            "Get channel manifest",
            "Reads one channel plugin manifest by kind: name, version, capabilities, limits and the JSON Schema of configuration and secrets.",
            Toolset::Org,
            Method::GET,
            "/admin/v1/orgs/{org_id}/manifests/{kind}",
            Effect::Read,
        )
        .with_args(ArgMapping::new().with_path(["org_id", "kind"])),
    ]
}
