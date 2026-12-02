
import { request } from "./client";

export const LIMIT_AGENTS = 200;

export type Agente = {
    id: string;
    org_id: string;
    name: string;
    slug: string;
    description: string;
    status: string;
    agent_type?: string;
    category?: string;
    default_department_id: string | null;
    human_handoff_enabled?: boolean;
    human_handoff_department_id: string | null;
    provider?: string;
    model?: string;
    temperature?: number | null;
    max_output_tokens?: number | null;
    max_context_tokens?: number;
    grouping_window_ms?: number;
    max_tool_rounds?: number;
    max_tool_calls_per_message?: number;
    rag_top_k?: number;
    rag_min_score?: number;
    product_category_ids?: string[];
    jev?: Record<string, unknown>;
    version: number;
    created_at: number;
    updated_at: number;
};

export async function listAgents(org: string): Promise<Agente[]> {
    const response = await request<{ items: Agente[]; next_cursor?: string | null }>(
        `/admin/v1/orgs/${encodeURIComponent(org)}/agents?limit=${LIMIT_AGENTS}`,
    );
    return response.items;
}

export type AgentCreate = {
    name: string;
    description?: string;
    slug?: string;
    department?: string | null;
    provider?: string;
    model?: string;
    type?: string;
    category?: string;
};

export type AgentChange = {
    name?: string;
    description?: string;
    status?: string;
    department?: string | null;
    handoff?: boolean;
    handoff_department?: string | null;
    provider?: string;
    model?: string;
    product_category_ids?: string[];
};

export async function createAgent(org: string, input: AgentCreate): Promise<Agente> {
    const body: Record<string, unknown> = { name: input.name };
    if (input.description !== undefined && input.description.trim() !== "") {
        body["description"] = input.description;
    }
    if (input.slug !== undefined && input.slug.trim() !== "") body["slug"] = input.slug;
    if (input.department !== undefined) body["department"] = input.department;
    if (input.provider !== undefined) body["provider"] = input.provider;
    if (input.model !== undefined) body["model"] = input.model;
    if (input.type !== undefined) body["type"] = input.type;
    if (input.category !== undefined) body["category"] = input.category;
    return request<Agente>(`/admin/v1/orgs/${encodeURIComponent(org)}/agents`, {
        method: "POST",
        body: JSON.stringify(body),
    });
}

export async function updateAgent(
    org: string,
    id: string,
    version: number,
    change: AgentChange,
): Promise<Agente> {
    const body: Record<string, unknown> = {};
    for (const [key, value] of Object.entries(change)) {
        if (value !== undefined) body[key] = value;
    }
    return request<Agente>(
        `/admin/v1/orgs/${encodeURIComponent(org)}/agents/${encodeURIComponent(id)}`,
        {
            method: "PATCH",
            headers: { "if-match": String(version) },
            body: JSON.stringify(body),
        },
    );
}

export async function deleteAgent(org: string, id: string, force = true): Promise<void> {
    const query = force ? "?force=true" : "";
    await request<unknown>(
        `/admin/v1/orgs/${encodeURIComponent(org)}/agents/${encodeURIComponent(id)}${query}`,
        { method: "DELETE" },
    );
}

export async function getAgent(org: string, id: string): Promise<Agente> {
    return request<Agente>(
        `/admin/v1/orgs/${encodeURIComponent(org)}/agents/${encodeURIComponent(id)}`,
    );
}
