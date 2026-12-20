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
            "Reads one organization by id: name, slug, status, configuration, version and active agent count.",
            Toolset::Org,
            Method::GET,
            "/admin/v1/orgs/{org_id}",
            Effect::Read,
        )
        .with_args(ArgMapping::new().with_path(["org_id"])),
    ]
}
