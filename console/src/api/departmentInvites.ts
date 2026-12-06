import { request } from "./client";
import type { components } from "./schema";

export type DepartmentInvite = components["schemas"]["DepartmentInviteJson"];

function base(org: string, departmentId: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/departments/${encodeURIComponent(departmentId)}/invites`;
}

export async function listDepartmentInvites(
    org: string,
    departmentId: string,
): Promise<DepartmentInvite[]> {
    const response = await request<{ invites: DepartmentInvite[] }>(
        base(org, departmentId),
    );
    return response.invites;
}

export async function createDepartmentInvite(
    org: string,
    departmentId: string,
    actorId: string,
): Promise<DepartmentInvite> {
    return request<DepartmentInvite>(base(org, departmentId), {
        method: "POST",
        body: JSON.stringify({ actor_id: actorId }),
    });
}

export async function revokeDepartmentInvite(
    org: string,
    departmentId: string,
    inviteId: string,
): Promise<void> {
    await request<void>(
        `${base(org, departmentId)}/${encodeURIComponent(inviteId)}`,
        { method: "DELETE" },
    );
}
