import { request } from "./client";

export type AccessToken = {
    id: string;
    org_id: string | null;
    label: string;
    status: string;
    created_at: number;
    revoked_at: number | null;
    access_level?: string | null;
    audience?: string;
};

export type CreatedAccessToken = {
    token: AccessToken;
    value: string;
};

export type TokenAudience = "api" | "mcp";

export type TokenCreateOptions = {
    accessLevel?: string;
    audience?: TokenAudience;
};

const LIMIT = 200;

export function tokensPath(org: string, audience?: TokenAudience): string {
    const base = `/admin/v1/orgs/${encodeURIComponent(org)}/tokens?limit=${LIMIT}`;
    return audience === undefined ? base : `${base}&audience=${audience}`;
}

export async function listTokens(org: string, audience?: TokenAudience): Promise<AccessToken[]> {
    const response = await request<{ items: AccessToken[] }>(tokensPath(org, audience));
    return response.items;
}

export async function createToken(
    org: string,
    label: string,
    options: TokenCreateOptions = {},
): Promise<CreatedAccessToken> {
    const body: Record<string, unknown> = { label };
    if (options.accessLevel !== undefined) body["access_level"] = options.accessLevel;
    if (options.audience !== undefined) body["audience"] = options.audience;
    return request<CreatedAccessToken>(
        `/admin/v1/orgs/${encodeURIComponent(org)}/tokens`,
        {
            method: "POST",
            body: JSON.stringify(body),
        },
    );
}

export async function revokeToken(org: string, id: string): Promise<void> {
    await request<void>(
        `/admin/v1/orgs/${encodeURIComponent(org)}/tokens/${encodeURIComponent(id)}`,
        { method: "DELETE" },
    );
}
