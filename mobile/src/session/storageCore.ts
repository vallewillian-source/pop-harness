import type { Org } from "@console/api/client";
import {
    isAccessLevel,
    isSessionRole,
    levelForRole,
    type AccessLevel,
    type SessionRole,
} from "@console/session/access";
import type { HumanUser } from "@console/session/human";

export const SESSION_STORAGE_KEY = "poph-console.sessao";
export const LAST_ORG_STORAGE_KEY = "poph-console.lastOrgId";
export const ACTIVE_TENANT_STORAGE_KEY = "poph-console.activeTenant";

export type SessionScope = "global" | "org";

export type StoredSession = {
    scope: SessionScope;
    orgs: Org[];
    kind: "human";
    role: SessionRole | null;
    level: AccessLevel;
    user: HumanUser;
};

export type SessionStorage = {
    readSession(): Promise<StoredSession | null>;
    writeSession(session: StoredSession): Promise<void>;
    clearSession(): Promise<void>;
    readLastOrgId(): Promise<string | null>;
    writeLastOrgId(orgId: string): Promise<void>;
    readActiveTenant(): Promise<string | null>;
    writeActiveTenant(tenantId: string): Promise<void>;
    clearActiveTenant(): Promise<void>;
};

function isRecord(value: unknown): value is Record<string, unknown> {
    return typeof value === "object" && value !== null && !Array.isArray(value);
}

function readUser(value: unknown): HumanUser | null {
    if (!isRecord(value)) return null;
    if (typeof value.id !== "string" || !Array.isArray(value.organizations)) return null;
    const organizations = value.organizations.filter(
        (item): item is HumanUser["organizations"][number] =>
            isRecord(item) && typeof item.org_id === "string" && Array.isArray(item.roles),
    );
    return {
        id: value.id,
        email: typeof value.email === "string" ? value.email : "",
        display_name: typeof value.display_name === "string" ? value.display_name : "",
        organizations,
    };
}

export function parseStoredSession(raw: string | null): StoredSession | null {
    if (raw === null || raw === "") return null;
    try {
        const loaded: unknown = JSON.parse(raw);
        if (!isRecord(loaded)) return null;
        if (loaded.kind !== "human") return null;
        if (!Array.isArray(loaded.orgs)) return null;
        const user = readUser(loaded.user);
        if (user === null) return null;
        const role = isSessionRole(loaded.role) ? loaded.role : null;
        return {
            scope: loaded.scope === "org" ? "org" : "global",
            orgs: loaded.orgs as Org[],
            kind: "human",
            role,
            level: isAccessLevel(loaded.level) ? loaded.level : levelForRole(role),
            user,
        };
    } catch {
        return null;
    }
}

export function serializeStoredSession(session: StoredSession): string {
    return JSON.stringify({
        scope: session.scope,
        orgs: session.orgs,
        kind: "human",
        role: session.role,
        level: session.level,
        user: session.user,
    });
}
