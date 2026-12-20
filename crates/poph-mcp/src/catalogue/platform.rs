use http::Method;

use super::spec::{ArgMapping, Effect, ToolSpec, Toolset};

pub(crate) fn tools() -> Vec<ToolSpec> {
    vec![
        ToolSpec::new(
            "orgs_list",
            "List organizations",
            "Lists organizations on the platform with pagination, version, status and active agent count. Available to platform identities only.",
            Toolset::Platform,
            Method::GET,
            "/admin/v1/orgs",
            Effect::Read,
        )
        .with_args(ArgMapping::new().with_query(["limit", "cursor", "cluster"]))
        .with_concise_fields(["config", "created_at", "updated_at"]),
        ToolSpec::new(
            "org_create",
            "Create organization",
            "Creates an organization with a name, optional slug, initial configuration and external tenant identifier. Requires a platform identity.",
            Toolset::Platform,
            Method::POST,
            "/admin/v1/orgs",
            Effect::Write,
        )
        .with_args(ArgMapping::new().with_body(["name", "slug", "config", "external_tenant_id"])),
        ToolSpec::new(
            "org_delete",
            "Delete organization",
            "Deletes an organization and everything it contains. Requires a platform identity; an organization with agents needs `force` set to true.",
            Toolset::Platform,
            Method::DELETE,
            "/admin/v1/orgs/{org_id}",
            Effect::Destructive,
        )
        .with_args(ArgMapping::new().with_path(["org_id"]).with_query(["force"])),
        ToolSpec::new(
            "cluster_reload",
            "Reload cluster map",
            "Reloads the static cluster map from cluster.toml and returns the fingerprint before and after, the instances and what changed. Requires a platform identity.",
            Toolset::Platform,
            Method::POST,
            "/admin/v1/cluster/reload",
            Effect::Write,
        ),
    ]
}
