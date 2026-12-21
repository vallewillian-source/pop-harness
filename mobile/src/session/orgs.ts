import { ApiError, request, type Org, type OrgList } from "@console/api/client";
import { platform } from "@console/platform";
import { translate } from "../i18n";

export {
    OrgSwitchError,
    activeLevel,
    activeRole,
    buildMemberships,
    decodeTokenOrgId,
    findActiveOrg,
    membershipForOrg,
} from "@console/session/organization";
export type { Membership, OrgSwitchErrorKind } from "@console/session/organization";

export const ORG_PICKER_PATH = "/orgs";

export function orgInboxPath(orgId: string): string {
    return `/orgs/${encodeURIComponent(orgId)}/inbox`;
}

export function findOrgByTenant(orgs: readonly Org[], orgId: string): Org | undefined {
    return orgs.find((org) => org.id === orgId || org.external_tenant_id === orgId);
}

export function resolveOrgLanding(orgs: readonly Org[], lastOrgId: string | null): string {
    const remembered = lastOrgId === null ? undefined : findOrgByTenant(orgs, lastOrgId);
    if (remembered !== undefined) return orgInboxPath(remembered.id);
    const first = orgs[0];
    if (orgs.length === 1 && first !== undefined) return orgInboxPath(first.id);
    return ORG_PICKER_PATH;
}

export async function loadOrgs(): Promise<Org[]> {
    const list = await request<OrgList>("/admin/v1/orgs?limit=200");
    return Array.isArray(list?.items) ? list.items : [];
}

export async function loadOrgsWithToken(accessToken: string): Promise<Org[]> {
    const adapter = platform();
    let response: Response;
    try {
        response = await adapter.fetch(`${adapter.apiBase}/admin/v1/orgs?limit=200`, {
            headers: { accept: "application/json", authorization: `Bearer ${accessToken}` },
        });
    } catch (error) {
        const reason = error instanceof Error ? error.message : String(error);
        throw new ApiError(0, "network", translate("client.networkError", { reason }));
    }
    const text = await response.text();
    let body: unknown;
    if (text !== "") {
        try {
            body = JSON.parse(text) as unknown;
        } catch {
            body = undefined;
        }
    }
    if (!response.ok) {
        const payload = body as { code?: unknown; message?: unknown } | undefined;
        const code = typeof payload?.code === "string" ? payload.code : `http_${response.status}`;
        const message =
            typeof payload?.message === "string" && payload.message !== ""
                ? payload.message
                : translate("client.httpError", { status: response.status });
        throw new ApiError(response.status, code, message);
    }
    const list = body as OrgList | undefined;
    return Array.isArray(list?.items) ? list.items : [];
}
