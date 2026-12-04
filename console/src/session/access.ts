export type SessionRole =
    | "viewer"
    | "operator"
    | "manager"
    | "admin"
    | "owner"
    | "service";

export type AccessLevel = "read" | "write" | "admin" | "platform";

const ROLE_LEVELS: Record<SessionRole, AccessLevel> = {
    viewer: "read",
    operator: "write",
    manager: "write",
    admin: "admin",
    owner: "admin",
    service: "write",
};

const LEVEL_RANK: Record<AccessLevel, number> = {
    read: 0,
    write: 1,
    admin: 2,
    platform: 3,
};

export function isSessionRole(value: unknown): value is SessionRole {
    return typeof value === "string" && value in ROLE_LEVELS;
}

export function isAccessLevel(value: unknown): value is AccessLevel {
    return typeof value === "string" && value in LEVEL_RANK;
}

export function roleLevel(role: SessionRole): AccessLevel {
    return ROLE_LEVELS[role];
}

export function levelRank(level: AccessLevel): number {
    return LEVEL_RANK[level];
}

export function allows(level: AccessLevel, required: AccessLevel): boolean {
    return levelRank(level) >= levelRank(required);
}

export function canAdmin(level: AccessLevel): boolean {
    return allows(level, "admin");
}

export function canWrite(level: AccessLevel): boolean {
    return allows(level, "write");
}

export function highestRole(roles: readonly string[]): SessionRole | null {
    let found: SessionRole | null = null;
    for (const role of roles) {
        if (!isSessionRole(role)) continue;
        if (found === null || levelRank(roleLevel(role)) > levelRank(roleLevel(found))) {
            found = role;
        }
    }
    return found;
}

export function levelForRole(role: SessionRole | null): AccessLevel {
    return role === null ? "read" : roleLevel(role);
}

export function levelFromRoles(roles: readonly string[]): AccessLevel {
    return levelForRole(highestRole(roles));
}
