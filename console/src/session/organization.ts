import type { Org } from "../api/client";
import { highestRole, levelForRole, type AccessLevel, type SessionRole } from "./access";
import type { HumanOrganization, HumanUser } from "./human";
import { platform, sessionStore } from "../platform";

export const ACTIVE_TENANT_KEY = "poph-console.activeTenant";
export const ORG_NOTICE_KEY = "poph-console.orgNotice";

export type OrgNoticeReason = "access-ended" | "switch-failed";

export type Membership = {
    tenantId: string;
    name: string;
    current: boolean;
};

export type OrgSwitchErrorKind =
    | "already-switching"
    | "no-human-session"
    | "not-a-member"
    | "switch-failed"
    | "org-not-mapped"
    | "lookup-failed";

export class OrgSwitchError extends Error {
    readonly kind: OrgSwitchErrorKind;
    readonly cause: unknown;

    constructor(kind: OrgSwitchErrorKind, cause?: unknown) {
        super(cause instanceof Error ? cause.message : `organization switch failed: ${kind}`);
        this.name = "OrgSwitchError";
        this.kind = kind;
        this.cause = cause;
    }
}

export function readActiveTenant(): string | null {
    try {
        const value = sessionStore().getItem(ACTIVE_TENANT_KEY)?.trim() ?? "";
        return value === "" ? null : value;
    } catch {
        return null;
    }
}

export function writeActiveTenant(tenantId: string): void {
    try {
        sessionStore().setItem(ACTIVE_TENANT_KEY, tenantId);
    } catch {
        return;
    }
}

export function clearActiveTenant(): void {
    try {
        sessionStore().removeItem(ACTIVE_TENANT_KEY);
    } catch {
        return;
    }
}

function isNoticeReason(value: string | null): value is OrgNoticeReason {
    return value === "access-ended" || value === "switch-failed";
}

export function writeOrgNotice(reason: OrgNoticeReason): void {
    try {
        sessionStore().setItem(ORG_NOTICE_KEY, reason);
    } catch {
        return;
    }
}

export function readOrgNotice(): OrgNoticeReason | null {
    try {
        const value = sessionStore().getItem(ORG_NOTICE_KEY);
        return isNoticeReason(value) ? value : null;
    } catch {
        return null;
    }
}

export function consumeOrgNotice(): OrgNoticeReason | null {
    const reason = readOrgNotice();
    clearOrgNotice();
    return reason;
}

export function clearOrgNotice(): void {
    try {
        sessionStore().removeItem(ORG_NOTICE_KEY);
    } catch {
        return;
    }
}

export function decodeTokenOrgId(token: string | null | undefined): string | null {
    if (typeof token !== "string" || token === "") return null;
    const segments = token.split(".");
    if (segments.length !== 3) return null;
    const payload = segments[1] ?? "";
    if (payload === "") return null;
    const padded = payload.replace(/-/g, "+").replace(/_/g, "/");
    try {
        const decoded = atob(padded + "=".repeat((4 - (padded.length % 4)) % 4));
        const parsed: unknown = JSON.parse(decoded);
        if (parsed === null || typeof parsed !== "object" || Array.isArray(parsed)) return null;
        const orgId = (parsed as Record<string, unknown>)["org_id"];
        return typeof orgId === "string" && orgId.trim() !== "" ? orgId.trim() : null;
    } catch {
        return null;
    }
}

export function orgHomePath(orgId: string): string {
    return `/orgs/${encodeURIComponent(orgId)}/inicio`;
}

export function navigateToOrgHome(orgId: string): void {
    platform().navigateHard(orgHomePath(orgId));
}

export function findActiveOrg(
    orgs: readonly Org[],
    tokenOrgId: string | null,
): Org | undefined {
    if (tokenOrgId === null) return undefined;
    return orgs.find(
        (org) => org.id === tokenOrgId || org.external_tenant_id === tokenOrgId,
    );
}

export function membershipForOrg(
    organizations: readonly HumanOrganization[],
    org: Org,
): HumanOrganization | undefined {
    const tenant = org.external_tenant_id ?? "";
    return organizations.find(
        (candidate) =>
            candidate.org_id === org.id || (tenant !== "" && candidate.org_id === tenant),
    );
}

export function activeMembership(
    user: HumanUser,
    orgs: readonly Org[],
    tokenOrgId: string | null,
): HumanOrganization | undefined {
    const active = findActiveOrg(orgs, tokenOrgId);
    if (active !== undefined) {
        const matched = membershipForOrg(user.organizations, active);
        if (matched !== undefined) return matched;
    }
    return user.organizations.length === 1 ? user.organizations[0] : undefined;
}

export function activeRole(
    user: HumanUser,
    orgs: readonly Org[],
    tokenOrgId: string | null,
): SessionRole | null {
    const membership = activeMembership(user, orgs, tokenOrgId);
    return membership === undefined ? null : highestRole(membership.roles);
}

export function activeLevel(
    user: HumanUser,
    orgs: readonly Org[],
    tokenOrgId: string | null,
): AccessLevel {
    return levelForRole(activeRole(user, orgs, tokenOrgId));
}

export function buildMemberships(
    user: HumanUser,
    orgs: readonly Org[],
    tokenOrgId: string | null,
): Membership[] {
    const active = findActiveOrg(orgs, tokenOrgId);
    return user.organizations.map((organization) => ({
        tenantId: organization.org_id,
        name: organization.name,
        current:
            (tokenOrgId !== null && organization.org_id === tokenOrgId) ||
            (active !== undefined &&
                (organization.org_id === active.id ||
                    (active.external_tenant_id !== null &&
                        active.external_tenant_id !== undefined &&
                        organization.org_id === active.external_tenant_id))),
    }));
}
