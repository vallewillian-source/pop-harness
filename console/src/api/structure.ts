
import { request } from "./client";
import type { components } from "./schema";
import { listAgents, type Agent } from "./agents";

export type AgentSummary = Agent;
export { listAgents };

export type Category = components["schemas"]["CategoryJson"];
export type Department = components["schemas"]["DepartmentJson"];
export type StructureRecord = Category | Department;
export type StructureType = "category" | "department";

const ROUTES: Record<StructureType, string> = {
    category: "categories",
    department: "departments",
};

const LIMIT_LIST = 200;

function path(org: string, kind: StructureType, id?: string): string {
    const base = `/admin/v1/orgs/${encodeURIComponent(org)}/${ROUTES[kind]}`;
    return id === undefined ? base : `${base}/${encodeURIComponent(id)}`;
}

export type StructureInput = {
    name: string;
    description?: string;
};

export type StructureChange = {
    name?: string;
    description?: string;
    status?: string;
};

export async function listStructure(
    kind: StructureType,
    org: string,
): Promise<StructureRecord[]> {
    const response = await request<{ items: StructureRecord[] }>(
        `${path(org, kind)}?limit=${LIMIT_LIST}`,
    );
    return response.items;
}

export async function getStructure(
    kind: StructureType,
    org: string,
    id: string,
): Promise<StructureRecord> {
    return request<StructureRecord>(path(org, kind, id));
}

export async function createStructure(
    kind: StructureType,
    org: string,
    input: StructureInput,
): Promise<StructureRecord> {
    const body: Record<string, unknown> = { name: input.name };
    if (input.description && input.description.trim()) {
        body["description"] = input.description;
    }
    return request<StructureRecord>(path(org, kind), {
        method: "POST",
        body: JSON.stringify(body),
    });
}

export async function updateStructure(
    kind: StructureType,
    org: string,
    id: string,
    version: number,
    change: StructureChange,
): Promise<StructureRecord> {
    const body: Record<string, unknown> = {};
    if (change.name !== undefined) body["name"] = change.name;
    if (change.description !== undefined) body["description"] = change.description;
    if (change.status !== undefined) body["status"] = change.status;
    return request<StructureRecord>(path(org, kind, id), {
        method: "PATCH",
        headers: { "if-match": String(version) },
        body: JSON.stringify(body),
    });
}

export async function deleteDepartment(org: string, id: string): Promise<void> {
    await request<void>(path(org, "department", id), { method: "DELETE" });
}

export async function deleteCategory(org: string, id: string, force: boolean): Promise<void> {
    const suffix = force ? "?force=true" : "";
    await request<void>(`${path(org, "category", id)}${suffix}`, { method: "DELETE" });
}

async function allPages<T>(basePath: string, withLimit = true): Promise<T[]> {
    const items: T[] = [];
    let cursor: string | null = null;
    do {
        const parts: string[] = [];
        if (withLimit) parts.push(`limit=${LIMIT_LIST}`);
        if (cursor) parts.push(`cursor=${encodeURIComponent(cursor)}`);
        const suffix = parts.length > 0 ? `${basePath.includes("?") ? "&" : "?"}${parts.join("&")}` : "";
        const response: { items: T[]; next_cursor: string | null } = await request(
            `${basePath}${suffix}`,
        );
        items.push(...response.items);
        cursor = response.next_cursor ?? null;
    } while (cursor);
    return items;
}

export type CategoryProduct = { id: string; name: string };

export async function categoryProducts(org: string, categoryId: string): Promise<CategoryProduct[]> {
    const all = await allPages<{ id: string; name: string; category_id: string | null }>(
        `/admin/v1/orgs/${encodeURIComponent(org)}/products?all=true`,
        false,
    );
    return all
        .filter((product) => product.category_id === categoryId)
        .map((product) => ({ id: product.id, name: product.name }));
}

export async function agentsUsingCategory(org: string, categoryId: string): Promise<AgentSummary[]> {
    const agents = await allPages<AgentSummary>(
        `/admin/v1/orgs/${encodeURIComponent(org)}/agents`,
    );
    const details = await Promise.all(
        agents.map((agent) =>
            request<AgentSummary>(
                `/admin/v1/orgs/${encodeURIComponent(org)}/agents/${encodeURIComponent(agent.id)}`,
            ),
        ),
    );
    return details.filter((agent) => agent.product_category_ids?.includes(categoryId));
}


export function agentsUsing(agents: AgentSummary[], departmentId: string): AgentSummary[] {
    return agents.filter(
        (agent) =>
            agent.default_department_id === departmentId ||
            agent.human_handoff_department_id === departmentId,
    );
}
