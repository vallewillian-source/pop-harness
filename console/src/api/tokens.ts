import { request } from "./client";

export type AccessToken = {
    id: string;
    org_id: string | null;
    label: string;
    status: string;
    created_at: number;
    revoked_at: number | null;
};

export type CreatedAccessToken = {
    token: AccessToken;
    value: string;
};

const LIMIT = 200;

export async function listTokens(org: string): Promise<AccessToken[]> {
    const response = await request<{ items: AccessToken[] }>(
        `/admin/v1/orgs/${encodeURIComponent(org)}/tokens?limit=${LIMIT}`,
    );
    return response.items;
}

export async function createToken(
    org: string,
    label: string,
): Promise<CreatedAccessToken> {
    return request<CreatedAccessToken>(
        `/admin/v1/orgs/${encodeURIComponent(org)}/tokens`,
        {
            method: "POST",
            body: JSON.stringify({ label }),
        },
    );
}

export async function revokeToken(org: string, id: string): Promise<void> {
    await request<void>(
        `/admin/v1/orgs/${encodeURIComponent(org)}/tokens/${encodeURIComponent(id)}`,
        { method: "DELETE" },
    );
}
