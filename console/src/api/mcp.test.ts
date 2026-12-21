import { describe, expect, it } from "vitest";
import { ApiError } from "./client";
import {
    MCP_ACTIVITY_LIMIT,
    getMcpSettings,
    isExternalActionPolicy,
    isMcpVersionConflict,
    listMcpActivity,
    mcpActivityPath,
    mcpSettingsPath,
    updateMcpSettings,
    versionConflictCurrent,
    type McpSettings,
} from "./mcp";
import { FakeServer } from "../testing/server";

const ORG = "org_1";

const SETTINGS: McpSettings = {
    enabled: false,
    endpoint_url: "https://harness.example.test/mcp",
    external_actions: "confirm_when_supported",
    instance_enabled: true,
    limits: { max_upload_bytes: 10485760, rate_per_minute: 120, write_rate_per_minute: 30 },
    protocol_versions: ["2026-07-28", "2025-11-25"],
    server_version: "0.5.0",
    toolsets: [
        {
            id: "org",
            enabled: true,
            writes: false,
            flags: [],
            tools: 6,
            read_tools: 4,
            write_tools: 2,
        },
    ],
    version: 0,
};

describe("MCP paths", () => {
    it("targets the organization MCP settings", () => {
        expect(mcpSettingsPath("a/b")).toBe("/admin/v1/orgs/a%2Fb/mcp");
        expect(mcpActivityPath(ORG)).toBe(
            `/admin/v1/orgs/${ORG}/mcp/activity?limit=${MCP_ACTIVITY_LIMIT}`,
        );
        expect(mcpActivityPath(ORG, 10)).toBe(`/admin/v1/orgs/${ORG}/mcp/activity?limit=10`);
    });
});

describe("MCP settings requests", () => {
    it("reads settings with GET", async () => {
        const server = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/mcp`, { status: 200, body: SETTINGS })
            .install();
        const settings = await getMcpSettings(ORG);
        expect(settings).toEqual(SETTINGS);
        expect(server.callsFor("GET", `/admin/v1/orgs/${ORG}/mcp`)).toHaveLength(1);
    });

    it("saves settings with PUT and the optimistic version", async () => {
        const saved = { ...SETTINGS, enabled: true, version: 1 };
        const server = new FakeServer()
            .respond("PUT", `/admin/v1/orgs/${ORG}/mcp`, { status: 200, body: saved })
            .install();
        const result = await updateMcpSettings(ORG, {
            enabled: true,
            external_actions: "always_confirm",
            toolsets: [{ id: "org", enabled: false, writes: true }],
            version: 0,
        });
        expect(result).toEqual(saved);
        const call = server.callsFor("PUT", `/admin/v1/orgs/${ORG}/mcp`)[0];
        expect(call?.body).toEqual({
            enabled: true,
            external_actions: "always_confirm",
            toolsets: [{ id: "org", enabled: false, writes: true }],
            version: 0,
        });
    });

    it("lists activity with the default limit and returns the items", async () => {
        const items = [
            {
                id: "aud_1",
                action: "mcp.tool_call",
                actor_id: "tok_1",
                actor_kind: "admin_token",
                created_at: 1_700_000_000_000,
                duration_ms: 12,
                entity: "mcp_tool",
                entity_id: "org_get",
                http_status: 200,
                key_label: "Claude",
                outcome: "success",
                tool: "org_get",
            },
        ];
        const server = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/mcp/activity`, {
                status: 200,
                body: { items, next_cursor: null },
            })
            .install();
        expect(await listMcpActivity(ORG)).toEqual(items);
        expect(server.callsFor("GET", `/admin/v1/orgs/${ORG}/mcp/activity`)[0]?.url).toContain(
            `limit=${MCP_ACTIVITY_LIMIT}`,
        );
    });

    it("recognizes a version conflict and reads the current version", () => {
        const conflict = new ApiError(409, "version_conflict", "changed", {
            expected_version: 2,
            current_version: 3,
        });
        expect(isMcpVersionConflict(conflict)).toBe(true);
        expect(versionConflictCurrent(conflict)).toBe(3);
        expect(isMcpVersionConflict(new ApiError(400, "validation_error", "bad"))).toBe(false);
        expect(isMcpVersionConflict(new Error("loose"))).toBe(false);
        expect(versionConflictCurrent(new ApiError(409, "version_conflict", "changed"))).toBeUndefined();
        expect(
            versionConflictCurrent(
                new ApiError(409, "version_conflict", "changed", { current_version: "3" }),
            ),
        ).toBeUndefined();
    });

    it("accepts only the three external action policies", () => {
        expect(isExternalActionPolicy("confirm_when_supported")).toBe(true);
        expect(isExternalActionPolicy("always_confirm")).toBe(true);
        expect(isExternalActionPolicy("off")).toBe(true);
        expect(isExternalActionPolicy("ask")).toBe(false);
    });
});
