use http::Method;

use super::spec::{ArgMapping, Effect, HeaderArg, ShapingHints, ToolSpec, Toolset};

const CASES: &str = "/admin/v1/orgs/{org_id}/cases";
const CASE: &str = "/admin/v1/orgs/{org_id}/cases/{case_id}";
const FLOW_RUNS: &str = "/admin/v1/orgs/{org_id}/cases/{case_id}/flow-runs";

const CASE_UNTRUSTED: [&str; 3] = ["external_peer", "channel", "closed_reason"];

fn case_if_match() -> HeaderArg {
    HeaderArg::new("if_match", "If-Match").with_description(
        "Current case version (`version` read from case_get) for the If-Match precondition.",
    )
}

fn execution_if_match() -> HeaderArg {
    HeaderArg::new("if_match", "If-Match").with_description(
        "Current execution version (`version` read from case_get executions) for the If-Match precondition.",
    )
}

pub(crate) fn tools() -> Vec<ToolSpec> {
    vec![
        ToolSpec::new(
            "cases_list",
            "List cases",
            "Lists interaction cases of the organization with optional filters: `status` (`open` or `closed`), `agent` id, `channel`, `since` (milliseconds since 1970) and cursor pagination. Cases visible to the caller only. Customer peer identifiers and channel text are fenced as untrusted data in the text block. Read-only.",
            Toolset::Cases,
            Method::GET,
            CASES,
            Effect::Read,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id"])
                .with_query(["status", "agent", "channel", "since", "limit", "cursor"]),
        )
        .with_shaping(ShapingHints::pagination("cursor", "next_cursor"))
        .with_untrusted_fields(CASE_UNTRUSTED),
        ToolSpec::new(
            "case_get",
            "Get case with executions",
            "Reads one case by id: channel, customer peer, status, open and close stamps, version, its executions with visited steps and answered field data, and the flows granted to the case agent. Customer peer data, field values and flow names are fenced as untrusted data in the text block; concise mode omits the execution list. Read-only.",
            Toolset::Cases,
            Method::GET,
            CASE,
            Effect::Read,
        )
        .with_args(ArgMapping::new().with_path(["org_id", "case_id"]))
        .with_concise_fields(["executions"])
        .with_untrusted_fields([
            "external_peer",
            "channel",
            "closed_reason",
            "data",
            "payload",
            "name",
            "result",
            "end_reason",
        ]),
        ToolSpec::new(
            "case_events_list",
            "List case events",
            "Reads the timeline events of one case in sequence order with cursor pagination. Event payloads may carry customer-authored text and are fenced as untrusted data in the text block. Read-only.",
            Toolset::Cases,
            Method::GET,
            "/admin/v1/orgs/{org_id}/cases/{case_id}/events",
            Effect::Read,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id", "case_id"])
                .with_query(["limit", "cursor"]),
        )
        .with_shaping(ShapingHints::pagination("cursor", "next_cursor"))
        .with_untrusted_fields(["payload", "actor_ref"]),
        ToolSpec::new(
            "case_flow_start",
            "Start a flow in a case",
            "Opens the given `flow_id` in the case at its start step, using the current case version in If-Match (from case_get). The flow must be granted to the case agent and have a published revision; a closed case fails with a conflict. Provide a unique `idempotency_key`: repeating the same key returns the execution the first call opened. Side effect: starts an interaction execution inside this case; the conversation continues under the flow steps.",
            Toolset::Cases,
            Method::POST,
            FLOW_RUNS,
            Effect::Write,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id", "case_id"])
                .with_body(["flow_id", "idempotency_key"])
                .with_headers([case_if_match()]),
        )
        .with_untrusted_fields([
            "external_peer",
            "channel",
            "closed_reason",
            "data",
            "payload",
            "result",
            "end_reason",
        ]),
        ToolSpec::new(
            "case_action_apply",
            "Apply an action to a flow execution",
            "Performs one attendant `action` of the current step of an execution, writing the given `fields`, using the current execution version in If-Match (from case_get). An action only the agent may perform, or a closed case, fails with a conflict; a version mismatch fails with a conflict too. Provide a unique `idempotency_key`: repeating the same key returns the current execution without a new event. Side effect: advances the interaction inside this case and may queue effects for the customer conversation.",
            Toolset::Cases,
            Method::POST,
            "/admin/v1/orgs/{org_id}/cases/{case_id}/flow-runs/{run_id}/actions",
            Effect::Write,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id", "case_id", "run_id"])
                .with_body(["action", "fields", "idempotency_key"])
                .with_headers([execution_if_match()]),
        )
        .with_untrusted_fields([
            "external_peer",
            "channel",
            "closed_reason",
            "data",
            "payload",
            "result",
            "end_reason",
        ]),
        ToolSpec::new(
            "case_flow_abandon",
            "Abandon a flow execution in a case",
            "Stops an active execution where it is, with a `reason` kept in the history, using the current execution version in If-Match (from case_get). Abandoning produces no effect and sends nothing to the customer; the case and its conversation stay open. An execution that is no longer active fails with a conflict. Provide a unique `idempotency_key`. Destructive for this execution: it cannot be resumed.",
            Toolset::Cases,
            Method::POST,
            "/admin/v1/orgs/{org_id}/cases/{case_id}/flow-runs/{run_id}/abandon",
            Effect::Destructive,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id", "case_id", "run_id"])
                .with_body(["reason", "idempotency_key"])
                .with_headers([execution_if_match()]),
        )
        .with_untrusted_fields([
            "external_peer",
            "channel",
            "closed_reason",
            "data",
            "payload",
            "result",
            "end_reason",
        ]),
        ToolSpec::new(
            "case_close",
            "Close case",
            "Ends the interaction: closes the linked conversation and the case together and abandons the active execution, using the current case version in If-Match (from case_get). With no linked conversation, only the case closes. A case already closed fails with a conflict. Destructive: the conversation stops taking messages until reopened.",
            Toolset::Cases,
            Method::POST,
            "/admin/v1/orgs/{org_id}/cases/{case_id}/close",
            Effect::Destructive,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id", "case_id"])
                .with_headers([case_if_match()]),
        )
        .with_untrusted_fields(CASE_UNTRUSTED),
    ]
}
