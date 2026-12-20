use http::Method;

use super::spec::{ArgMapping, Effect, ToolSpec, Toolset};

pub(crate) fn tools() -> Vec<ToolSpec> {
    vec![
        ToolSpec::new(
            "analytics_conversations",
            "Conversation analytics",
            "Reads the conversation report for a time window: totals, resolution and transfer counts, and breakdowns by day, agent and channel.",
            Toolset::Analytics,
            Method::GET,
            "/admin/v1/orgs/{org_id}/analytics/conversations",
            Effect::Read,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id"])
                .with_query(["from", "to", "agent_id", "channel", "tz_offset_minutes"]),
        )
        .with_concise_fields(["by_day"]),
        ToolSpec::new(
            "analytics_sla",
            "SLA analytics",
            "Reads the service level report: age buckets of open cases and the stale items with channel, peer, current step and age.",
            Toolset::Analytics,
            Method::GET,
            "/admin/v1/orgs/{org_id}/analytics/sla",
            Effect::Read,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id"])
                .with_query(["to", "now", "limit", "age_bounds_minutes"]),
        )
        .with_untrusted_fields(["peer", "client_name"]),
        ToolSpec::new(
            "usage_tokens",
            "Token usage",
            "Reads aggregated token usage of the organization between two epoch-millisecond bounds: totals, cost, turns and breakdowns by agent and day.",
            Toolset::Analytics,
            Method::GET,
            "/admin/v1/orgs/{org_id}/usage/tokens",
            Effect::Read,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id"])
                .with_query(["from", "to"]),
        ),
        ToolSpec::new(
            "operational_summary",
            "Operational summary",
            "Reads the operational summary of the organization for a time window: open and closed cases, open conversations, average resolution time and active flow nodes.",
            Toolset::Analytics,
            Method::GET,
            "/admin/v1/orgs/{org_id}/analytics/operational-summary",
            Effect::Read,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id"])
                .with_query(["from", "to"]),
        ),
    ]
}
