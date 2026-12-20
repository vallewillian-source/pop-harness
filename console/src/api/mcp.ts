import { ApiError, request } from "./client";
import type { components } from "./schema";

export type McpSettings = components["schemas"]["McpSettingsJson"];
export type McpToolset = components["schemas"]["McpSettingsJson"]["toolsets"][number];
export type McpToolsetInput = components["schemas"]["McpToolsetInput"];
export type McpLimits = components["schemas"]["McpSettingsJson"]["limits"];
export type McpActivity = components["schemas"]["ListJson_McpActivityJson"]["items"][number];
export type UpdateMcpSettings = components["schemas"]["UpdateMcpSettings"];

export type ExternalActionPolicy = "confirm_when_supported" | "always_confirm" | "off";

export const EXTERNAL_ACTION_POLICIES: readonly ExternalActionPolicy[] = [
    "confirm_when_supported",
    "always_confirm",
    "off",
];

export const MCP_ACTIVITY_LIMIT = 50;

export function isExternalActionPolicy(value: string): value is ExternalActionPolicy {
    return (EXTERNAL_ACTION_POLICIES as readonly string[]).includes(value);
}

export function mcpSettingsPath(org: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/mcp`;
}

export function mcpActivityPath(org: string, limit = MCP_ACTIVITY_LIMIT): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/mcp/activity?limit=${limit}`;
}

export async function getMcpSettings(org: string): Promise<McpSettings> {
    return request<McpSettings>(mcpSettingsPath(org));
}

export async function updateMcpSettings(
    org: string,
    input: UpdateMcpSettings,
): Promise<McpSettings> {
    return request<McpSettings>(mcpSettingsPath(org), {
        method: "PUT",
        body: JSON.stringify(input),
    });
}

export async function listMcpActivity(
    org: string,
    limit = MCP_ACTIVITY_LIMIT,
): Promise<McpActivity[]> {
    const response = await request<{ items: McpActivity[] }>(mcpActivityPath(org, limit));
    return response.items;
}

export function isMcpVersionConflict(error: unknown): boolean {
    return error instanceof ApiError && error.status === 409;
}

export function versionConflictCurrent(error: unknown): number | undefined {
    if (!(error instanceof ApiError)) return undefined;
    if (error.status !== 409) return undefined;
    const details = error.details;
    if (details === null || typeof details !== "object") return undefined;
    const current = (details as Record<string, unknown>)["current_version"];
    return typeof current === "number" && Number.isFinite(current) ? current : undefined;
}
