
import { ApiError, request, requestFlow } from "./client";

export const LIMIT_AGENTS = 200;

export type Agent = {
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
    max_tool_rounds?: number;
    max_tool_calls_per_message?: number;
    rag_top_k?: number;
    rag_min_score?: number;
    product_category_ids?: string[];
    jev?: Record<string, unknown>;
    avatar_version?: string | null;
    avatar_border_color?: string | null;
    version: number;
    created_at: number;
    updated_at: number;
};

export function patchAgentAvatar(
    agent: Agent,
    version: string | null,
    borderColor: string | null,
): Agent {
    const nextVersion = version === null || version === "" ? null : version;
    const nextColor = borderColor === null || borderColor === "" ? null : borderColor;
    if (
        (agent.avatar_version ?? null) === nextVersion &&
        (agent.avatar_border_color ?? null) === nextColor
    ) {
        return agent;
    }
    return {
        ...agent,
        avatar_version: nextVersion,
        avatar_border_color: nextColor,
    };
}

export function patchAgentsAvatars(
    agents: Agent[],
    agentId: string,
    version: string | null,
    borderColor: string | null,
): Agent[] {
    let changed = false;
    const next = agents.map((agent) => {
        if (agent.id !== agentId) return agent;
        const patched = patchAgentAvatar(agent, version, borderColor);
        if (patched !== agent) changed = true;
        return patched;
    });
    return changed ? next : agents;
}

export async function listAgents(org: string): Promise<Agent[]> {
    const response = await request<{ items: Agent[]; next_cursor?: string | null }>(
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
    avatar_border_color?: string | null;
};

export async function createAgent(org: string, input: AgentCreate): Promise<Agent> {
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
    return request<Agent>(`/admin/v1/orgs/${encodeURIComponent(org)}/agents`, {
        method: "POST",
        body: JSON.stringify(body),
    });
}

export async function updateAgent(
    org: string,
    id: string,
    version: number,
    change: AgentChange,
): Promise<Agent> {
    const body: Record<string, unknown> = {};
    for (const [key, value] of Object.entries(change)) {
        if (value !== undefined) body[key] = value;
    }
    return request<Agent>(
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

export function agentAvatarPath(org: string, id: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/agents/${encodeURIComponent(id)}/avatar`;
}

export type UploadAgentAvatarOptions = {
    borderColor?: string | null;
    version?: number;
};

export async function uploadAgentAvatar(
    org: string,
    id: string,
    file: File,
    options: UploadAgentAvatarOptions = {},
): Promise<Agent> {
    const form = new FormData();
    form.append("file", file, file.name);
    if (options.borderColor !== undefined) {
        form.append("border_color", options.borderColor ?? "");
    }
    const headers = new Headers();
    if (options.version !== undefined) {
        headers.set("if-match", String(options.version));
    }
    const response = await requestFlow(agentAvatarPath(org, id), {
        method: "PUT",
        headers,
        body: form,
    });
    const text = await response.text();
    if (text.trim() === "") {
        throw new ApiError(0, "network", "the avatar upload answered without an agent");
    }
    return JSON.parse(text) as Agent;
}

export async function deleteAgentAvatar(
    org: string,
    id: string,
    version?: number,
): Promise<Agent> {
    return request<Agent>(agentAvatarPath(org, id), {
        method: "DELETE",
        headers: version === undefined ? {} : { "if-match": String(version) },
    });
}

export async function getAgent(org: string, id: string): Promise<Agent> {
    return request<Agent>(
        `/admin/v1/orgs/${encodeURIComponent(org)}/agents/${encodeURIComponent(id)}`,
    );
}
