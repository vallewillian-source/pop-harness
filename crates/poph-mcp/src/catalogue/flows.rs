use http::Method;

use super::spec::{ArgMapping, Effect, HeaderArg, ShapingHints, ToolSpec, Toolset};

const FLOWS: &str = "/admin/v1/orgs/{org_id}/flows";
const FLOW: &str = "/admin/v1/orgs/{org_id}/flows/{flow_id}";
const FLOW_PUBLICATIONS: &str = "/admin/v1/orgs/{org_id}/flow-publications";

const FLOW_TEXT_UNTRUSTED: [&str; 4] = ["name", "description", "draft_source", "source"];
const FLOW_GET_UNTRUSTED: [&str; 5] = ["name", "description", "draft_source", "source", "prompt"];

fn flow_if_match() -> HeaderArg {
    HeaderArg::new("if_match", "If-Match").with_description(
        "Current flow version (`version` read from flow_get or flows_list) for the If-Match precondition.",
    )
}

pub(crate) fn tools() -> Vec<ToolSpec> {
    vec![
        ToolSpec::new(
            "flows_list",
            "List flows",
            "Lists the flows of the organization with an optional status filter (`active` or `inactive`) and cursor pagination. Each item carries id, slug, name, description, status, current revision and version; the draft script is not included. Flow names and descriptions are member-authored text and are fenced as untrusted data in the text block. Read-only.",
            Toolset::Flows,
            Method::GET,
            FLOWS,
            Effect::Read,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id"])
                .with_query(["status", "limit", "cursor"]),
        )
        .with_shaping(ShapingHints::pagination("cursor", "next_cursor"))
        .with_untrusted_fields(["name", "description"]),
        ToolSpec::new(
            "flow_get",
            "Get flow",
            "Reads one flow by id with its draft script and the revision applying today (`revision`, null when never published). Flow name, description and script text are member-authored and are fenced as untrusted data in the text block; concise mode omits the draft script. Read-only.",
            Toolset::Flows,
            Method::GET,
            FLOW,
            Effect::Read,
        )
        .with_args(ArgMapping::new().with_path(["org_id", "flow_id"]))
        .with_concise_fields(["draft_source"])
        .with_untrusted_fields(FLOW_GET_UNTRUSTED),
        ToolSpec::new(
            "flow_create",
            "Create flow from a script",
            "Creates a flow from the script text in `source`; the flow id, name and description come from the script. With `publish: true`, revision 1 is published in the same call; otherwise only the draft is stored and nothing goes live. An invalid script fails with the validation diagnostics and nothing is written. The response includes the draft script; flow text is fenced as untrusted data in the text block. Side effect: creates the flow record.",
            Toolset::Flows,
            Method::POST,
            FLOWS,
            Effect::Write,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id"])
                .with_body(["source", "publish"]),
        )
        .with_concise_fields(["draft_source"])
        .with_untrusted_fields(FLOW_GET_UNTRUSTED),
        ToolSpec::new(
            "flow_update",
            "Update flow draft or metadata",
            "Changes only the fields sent: name, description, status (`active` or `inactive`) and draft script `source`, using the current flow version in If-Match (from flow_get); a stale version fails with a conflict. A new draft may be invalid; only publishing requires a valid script. Updating the draft or the name does not change any live conversation: conversations already running keep the revision they started on. Side effect: changes the stored draft and metadata.",
            Toolset::Flows,
            Method::PATCH,
            FLOW,
            Effect::Write,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id", "flow_id"])
                .with_body(["name", "description", "status", "source"])
                .with_headers([flow_if_match()]),
        )
        .with_concise_fields(["draft_source"])
        .with_untrusted_fields(FLOW_GET_UNTRUSTED),
        ToolSpec::new(
            "flow_delete",
            "Delete flow",
            "Deletes a flow. Destructive and cannot be undone. When the flow has active executions, deletion fails with a conflict unless `force` is `true`, which abandons those executions first and reports `abandoned_runs`. Deleting a flow ends its active interactions; conversations already closed are not affected.",
            Toolset::Flows,
            Method::DELETE,
            FLOW,
            Effect::Destructive,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id", "flow_id"])
                .with_query(["force"]),
        ),
        ToolSpec::new(
            "flow_publish",
            "Publish flow draft as a new revision",
            "Publishes the stored draft (or the `source` text sent instead) as a new immutable revision, using the current flow version in If-Match (from flow_get); a stale version or an invalid script fails and nothing is written. Publishing does not move conversations already running: each active interaction stays on the revision it started with, and only new interactions use the new revision. This changes what future customer conversations will follow. Side effect: creates a new published revision.",
            Toolset::Flows,
            Method::POST,
            "/admin/v1/orgs/{org_id}/flows/{flow_id}/publish",
            Effect::Write,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id", "flow_id"])
                .with_body(["source"])
                .with_headers([flow_if_match()]),
        )
        .with_untrusted_fields(FLOW_TEXT_UNTRUSTED),
        ToolSpec::new(
            "flow_revisions_list",
            "List flow revisions",
            "Lists the published revisions of a flow in number order with cursor pagination. Read-only.",
            Toolset::Flows,
            Method::GET,
            "/admin/v1/orgs/{org_id}/flows/{flow_id}/revisions",
            Effect::Read,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id", "flow_id"])
                .with_query(["limit", "cursor"]),
        )
        .with_shaping(ShapingHints::pagination("cursor", "next_cursor")),
        ToolSpec::new(
            "flow_revision_get",
            "Get flow revision",
            "Reads one published revision by number with its full script text, compiled definition, hash and resolutions. The script text is member-authored and is fenced as untrusted data in the text block; concise mode omits the script and the definition. Read-only.",
            Toolset::Flows,
            Method::GET,
            "/admin/v1/orgs/{org_id}/flows/{flow_id}/revisions/{number}",
            Effect::Read,
        )
        .with_args(ArgMapping::new().with_path(["org_id", "flow_id", "number"]))
        .with_concise_fields(["source", "definition"])
        .with_untrusted_fields(["source"]),
        ToolSpec::new(
            "flow_diff",
            "Compare flow revisions",
            "Compares two published revisions of a flow (defaults: current minus one against current) and reports what changed plus, per revision, how many active executions are on it. The active counts tell whether publishing now leaves someone mid-interaction on the old version; those interactions keep their revision. Read-only.",
            Toolset::Flows,
            Method::GET,
            "/admin/v1/orgs/{org_id}/flows/{flow_id}/diff",
            Effect::Read,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id", "flow_id"])
                .with_query(["from", "to"]),
        ),
        ToolSpec::new(
            "flow_preview",
            "Preview flow prompt at a step",
            "Reads the prompt block the agent would see at a step of the currently published revision (default: the start step); nothing is sent to any customer and nothing is written. The prompt text is generated from the member-authored script and is fenced as untrusted data in the text block. Read-only.",
            Toolset::Flows,
            Method::GET,
            "/admin/v1/orgs/{org_id}/flows/{flow_id}/preview",
            Effect::Read,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id", "flow_id"])
                .with_query(["step"]),
        )
        .with_untrusted_fields(FLOW_GET_UNTRUSTED),
        ToolSpec::new(
            "flow_validate",
            "Validate flow script",
            "Compiles the script text in `source` and returns `valid`, the compiled IR, the diagnostics with line and column, and the department resolutions. Pure check: it writes nothing, publishes nothing and touches no conversation, so repeating the same input always returns the same result. The script text is fenced as untrusted data in the text block; concise mode omits the IR. Read-only and idempotent.",
            Toolset::Flows,
            Method::POST,
            "/admin/v1/orgs/{org_id}/flows/validate",
            Effect::Read,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id"])
                .with_body(["source"]),
        )
        .with_concise_fields(["ir"])
        .with_untrusted_fields(FLOW_TEXT_UNTRUSTED),
        ToolSpec::new(
            "flow_format",
            "Format flow script",
            "Returns the script text in `source` rewritten in canonical form, or a validation error when the script does not compile. Pure transformation: it writes nothing and touches no conversation, so repeating the same input returns the same result. The script text is fenced as untrusted data in the text block. Read-only and idempotent.",
            Toolset::Flows,
            Method::POST,
            "/admin/v1/orgs/{org_id}/flows/format",
            Effect::Read,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id"])
                .with_body(["source"]),
        )
        .with_untrusted_fields(FLOW_TEXT_UNTRUSTED),
        ToolSpec::new(
            "flow_authoring_project",
            "Project flow script for authoring",
            "Reads the projection of the script text in `source` used by visual authoring tools: steps, anchors and diagnostics, with the source kept byte for byte. Pure read of the given text: it writes nothing, publishes nothing and touches no conversation, so repeating the same input returns the same result. Script text is fenced as untrusted data in the text block. Read-only and idempotent.",
            Toolset::Flows,
            Method::POST,
            "/admin/v1/orgs/{org_id}/flows/authoring/project",
            Effect::Read,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id"])
                .with_body(["source"]),
        )
        .with_untrusted_fields(FLOW_TEXT_UNTRUSTED),
        ToolSpec::new(
            "flow_authoring_lower",
            "Lower flow authoring edits",
            "Lowers visual authoring edits over a kept `source` with its `digest`, or a fresh typed `document`, into script text. Pure transformation of the given input: it writes nothing, publishes nothing and touches no conversation, so repeating the same input returns the same result; a digest mismatch fails with a conflict. Script text is fenced as untrusted data in the text block. Read-only and idempotent.",
            Toolset::Flows,
            Method::POST,
            "/admin/v1/orgs/{org_id}/flows/authoring/lower",
            Effect::Read,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id"])
                .with_body(["source", "digest", "edits", "document"]),
        )
        .with_untrusted_fields(FLOW_TEXT_UNTRUSTED),
        ToolSpec::new(
            "flow_simulate",
            "Simulate flow script offline",
            "Runs the flow engine offline over the draft script `source` with its SHA-256 `digest` and the bounded typed `actions` conversation, returning the trace of steps, effects and failures. Pure simulation: it writes nothing, publishes nothing, sends nothing to any customer and touches no conversation, so repeating the same input returns the same result; a digest mismatch fails with a conflict. Script text is fenced as untrusted data in the text block. Read-only and idempotent.",
            Toolset::Flows,
            Method::POST,
            "/admin/v1/orgs/{org_id}/flows/authoring/simulate",
            Effect::Read,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id"])
                .with_body(["source", "digest", "actions", "stop"]),
        )
        .with_untrusted_fields(FLOW_TEXT_UNTRUSTED),
        ToolSpec::new(
            "flow_publication_create",
            "Publish a reviewed flow source",
            "Publishes the reviewed script `source` as a new revision in one transaction, or creates the flow with `create: true` and its `slug`. Requires the SHA-256 `digest` (64 hex) of the exact source and a stable `operation_id` UUID: repeating the same key with the same input returns the stored receipt and writes nothing again. On an update, send `flow_id` and the current flow version in If-Match. Publishing does not move conversations already running: each active interaction stays on the revision it started with, and only new interactions use the new revision. This changes what future customer conversations will follow. Side effect: creates a flow or a new published revision.",
            Toolset::Flows,
            Method::POST,
            FLOW_PUBLICATIONS,
            Effect::Write,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id"])
                .with_body(["operation_id", "digest", "source", "create", "slug", "flow_id"])
                .with_headers([flow_if_match()]),
        )
        .with_untrusted_fields(FLOW_TEXT_UNTRUSTED),
        ToolSpec::new(
            "flow_publication_status_set",
            "Set flow active or inactive",
            "Switches a flow between `active` and `inactive` using the current flow version in If-Match (from flow_get); a stale version fails with a conflict. An inactive flow is no longer offered to new interactions, but conversations already running it keep going on their started revision until they finish or are abandoned. Side effect: changes whether new interactions may start this flow.",
            Toolset::Flows,
            Method::PATCH,
            "/admin/v1/orgs/{org_id}/flow-publications/status/{flow_id}",
            Effect::Write,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id", "flow_id"])
                .with_body(["status"])
                .with_headers([flow_if_match()]),
        ),
        ToolSpec::new(
            "flow_publication_get",
            "Get flow publication receipt",
            "Reads the stored receipt of one publication operation by its stable `operation_id` in this organization: outcome, flow, revision, digest, actor and warnings. Read-only.",
            Toolset::Flows,
            Method::GET,
            "/admin/v1/orgs/{org_id}/flow-publications/{operation_id}",
            Effect::Read,
        )
        .with_args(ArgMapping::new().with_path(["org_id", "operation_id"]))
        .with_untrusted_fields(FLOW_TEXT_UNTRUSTED),
        ToolSpec::new(
            "flow_runs_list",
            "List flow runs",
            "Lists recent executions (runs) of one flow, newest first, with optional `status` and `revision` filters and cursor pagination. Identifiers and typed outcomes only; no message text. Read-only.",
            Toolset::Flows,
            Method::GET,
            "/admin/v1/orgs/{org_id}/flows/{flow_id}/runs",
            Effect::Read,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id", "flow_id"])
                .with_query(["status", "revision", "limit", "cursor"]),
        )
        .with_shaping(ShapingHints::pagination("cursor", "next_cursor")),
        ToolSpec::new(
            "flow_run_get",
            "Get flow run detail",
            "Reads one execution (run) of a flow pinned to its exact immutable revision: summary, case, flow and revision references, visited steps, the redacted event timeline and effects, with separate event and effect cursors. Customer-related text inside events and visited field data is fenced as untrusted data in the text block; concise mode omits the timeline and effects. Read-only.",
            Toolset::Flows,
            Method::GET,
            "/admin/v1/orgs/{org_id}/flows/{flow_id}/runs/{run_id}",
            Effect::Read,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id", "flow_id", "run_id"])
                .with_query(["limit", "event_cursor", "effect_cursor"]),
        )
        .with_concise_fields(["events", "effects"])
        .with_untrusted_fields(["payload", "data", "result", "end_reason", "external_peer"]),
    ]
}
