import { request } from "./client";
import type { components } from "./schema";

export type DepartmentInvite = components["schemas"]["DepartmentInviteJson"];
export type DepartmentInviteList = components["schemas"]["DepartmentInviteListJson"];

function actorBase(org: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/department-invites`;
}

function departmentBase(org: string, departmentId: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/departments/${encodeURIComponent(departmentId)}/invites`;
}

export async function listMyDepartmentInvites(org: string): Promise<DepartmentInvite[]> {
    const response = await request<DepartmentInviteList>(actorBase(org));
    return response.invites ?? [];
}

export async function acceptDepartmentInvite(
    org: string,
    inviteId: string,
): Promise<DepartmentInvite> {
    return request<DepartmentInvite>(
        `${actorBase(org)}/${encodeURIComponent(inviteId)}/accept`,
        { method: "POST" },
    );
}

export async function declineDepartmentInvite(
    org: string,
    inviteId: string,
): Promise<void> {
    await request<{ id: string; declined: boolean }>(
        `${actorBase(org)}/${encodeURIComponent(inviteId)}/decline`,
        { method: "POST" },
    );
}

export async function listDepartmentInvites(
    org: string,
    departmentId: string,
): Promise<DepartmentInvite[]> {
    const response = await request<{ invites: DepartmentInvite[] }>(
        departmentBase(org, departmentId),
    );
    return response.invites;
}

export async function createDepartmentInvite(
    org: string,
    departmentId: string,
    actorId: string,
): Promise<DepartmentInvite> {
    return request<DepartmentInvite>(departmentBase(org, departmentId), {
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
        `${departmentBase(org, departmentId)}/${encodeURIComponent(inviteId)}`,
        { method: "DELETE" },
    );
}
