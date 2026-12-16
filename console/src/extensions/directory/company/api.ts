import { request } from "../../../api/client";

export const DIRECTORY_ROLES = [
    "viewer",
    "operator",
    "manager",
    "admin",
    "owner",
] as const;

export type DirectoryRole = (typeof DIRECTORY_ROLES)[number];

const ROLE_RANK: Record<DirectoryRole, number> = {
    viewer: 1,
    operator: 2,
    manager: 3,
    admin: 4,
    owner: 5,
};

export type DirectoryMember = {
    id: string;
    name: string;
    email: string;
    roles: string[];
    status: string;
    version: string;
};

export type DirectoryInvitation = {
    id: string;
    email: string;
    role: string;
    status: string;
    delivery: string;
    expires_at: string;
    created_at: string;
};

export type DirectorySnapshot = {
    organization_id: string;
    members: DirectoryMember[];
    invitations: DirectoryInvitation[];
};

export type DepartmentMembership = {
    department_id: string;
    actor_ids: string[];
    actors?: { actor_id: string; display_name: string | null }[];
};

export type DirectoryDepartment = {
    id: string;
    name: string;
    status?: string;
};

export type DepartmentDirectory = {
    departments: DirectoryDepartment[];
    memberships: DepartmentMembership[];
};

export type DirectoryPerson = {
    member: DirectoryMember;
    departments: DirectoryDepartment[];
};

export type DirectoryRemoval = {
    cleanup_id: string;
    status: string;
};

export type DirectoryCleanup = {
    status: string;
};

type Page<T> = {
    items: T[];
    next_cursor?: string | null;
};

const PAGE_LIMIT = 200;

export function isDirectoryRole(value: string): value is DirectoryRole {
    return (DIRECTORY_ROLES as readonly string[]).includes(value);
}

export function highestDirectoryRole(
    roles: readonly string[],
): DirectoryRole | null {
    let highest: DirectoryRole | null = null;
    for (const role of roles) {
        if (!isDirectoryRole(role)) continue;
        if (highest === null || ROLE_RANK[role] > ROLE_RANK[highest]) {
            highest = role;
        }
    }
    return highest;
}

export function grantableDirectoryRoles(
    actorRoles: readonly string[],
): DirectoryRole[] {
    const highest = highestDirectoryRole(actorRoles);
    if (highest === "owner") return [...DIRECTORY_ROLES];
    if (highest === "admin") return ["viewer", "operator", "manager"];
    return [];
}

export function actorIdForMember(memberId: string): string {
    return `user:${memberId}`;
}

export function joinDirectoryPeople(
    snapshot: DirectorySnapshot,
    directory: DepartmentDirectory | null,
): DirectoryPerson[] {
    if (directory === null) {
        return snapshot.members.map((member) => ({ member, departments: [] }));
    }
    const names = new Map(
        directory.departments.map((department) => [department.id, department]),
    );
    const byActor = new Map<string, string[]>();
    for (const group of directory.memberships) {
        for (const actor of group.actor_ids) {
            const current = byActor.get(actor) ?? [];
            if (!current.includes(group.department_id)) {
                current.push(group.department_id);
            }
            byActor.set(actor, current);
        }
    }
    return snapshot.members.map((member) => {
        const ids = byActor.get(actorIdForMember(member.id)) ?? [];
        const departments = ids
            .map((id) => names.get(id))
            .filter((department): department is DirectoryDepartment => department !== undefined)
            .sort((left, right) => left.name.localeCompare(right.name));
        return { member, departments };
    });
}

function pagePath(base: string, cursor: string | null): string {
    const parameters = new URLSearchParams({ limit: String(PAGE_LIMIT) });
    if (cursor !== null) parameters.set("cursor", cursor);
    return `${base}?${parameters.toString()}`;
}

async function allPages<T>(base: string): Promise<T[]> {
    const items: T[] = [];
    const seen = new Set<string>();
    let cursor: string | null = null;
    do {
        const page: Page<T> = await request<Page<T>>(pagePath(base, cursor));
        items.push(...page.items);
        const next: string | null = page.next_cursor ?? null;
        cursor = next !== null && !seen.has(next) ? next : null;
        if (next !== null) seen.add(next);
    } while (cursor !== null);
    return items;
}

export async function getDirectory(): Promise<DirectorySnapshot> {
    const snapshot = await request<DirectorySnapshot>("/v1/directory/members");
    return {
        organization_id: snapshot.organization_id ?? "",
        members: Array.isArray(snapshot.members) ? snapshot.members : [],
        invitations: Array.isArray(snapshot.invitations) ? snapshot.invitations : [],
    };
}

export async function getDepartmentDirectory(
    org: string,
): Promise<DepartmentDirectory> {
    const base = `/admin/v1/orgs/${encodeURIComponent(org)}`;
    const [departments, memberships] = await Promise.all([
        allPages<DirectoryDepartment>(`${base}/departments`),
        allPages<DepartmentMembership>(`${base}/members`),
    ]);
    return { departments, memberships };
}

export async function inviteDirectoryMember(
    email: string,
    role: DirectoryRole,
): Promise<DirectoryInvitation> {
    const response = await request<{ invitation: DirectoryInvitation }>(
        "/v1/directory/invitations",
        {
            method: "POST",
            body: JSON.stringify({ email, role }),
        },
    );
    return response.invitation;
}

export async function updateDirectoryRoles(
    userId: string,
    roles: readonly DirectoryRole[],
    version: string,
): Promise<DirectoryMember> {
    const response = await request<{ member: DirectoryMember }>(
        `/v1/directory/members/${encodeURIComponent(userId)}/roles`,
        {
            method: "PUT",
            body: JSON.stringify({ roles, version }),
        },
    );
    return response.member;
}

export async function replaceDepartmentMembers(
    org: string,
    departmentId: string,
    actorIds: readonly string[],
): Promise<DepartmentMembership> {
    return request<DepartmentMembership>(
        `/admin/v1/orgs/${encodeURIComponent(org)}/departments/${encodeURIComponent(departmentId)}/members`,
        {
            method: "PUT",
            body: JSON.stringify({ actor_ids: [...actorIds] }),
        },
    );
}

export async function removeDirectoryMember(
    userId: string,
): Promise<DirectoryRemoval> {
    return request<DirectoryRemoval>(
        `/v1/directory/members/${encodeURIComponent(userId)}`,
        { method: "DELETE" },
    );
}

export async function getDirectoryCleanup(
    cleanupId: string,
): Promise<DirectoryCleanup> {
    return request<DirectoryCleanup>(
        `/v1/directory/cleanup/${encodeURIComponent(cleanupId)}`,
    );
}
