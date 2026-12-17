import type { ApiClient } from "./api";

export interface JsonRecord {
    id: string;
    [key: string]: unknown;
}

export interface CreatedOrg extends JsonRecord {
    name?: string;
    slug?: string;
    external_tenant_id?: string | null;
}

export interface OrgTokenCreated {
    token: JsonRecord;
    value: string;
}

export interface CreateOrgInput {
    name: string;
    slug?: string;
    externalTenantId?: string | null;
}

export interface CreateDepartmentInput {
    name: string;
    description?: string;
}

export interface CreateAgentInput {
    name: string;
    slug?: string;
    departmentId?: string;
    handoffDepartmentId?: string;
    description?: string;
    model?: string;
    provider?: string;
}

export interface CreateKnowledgeGroupInput {
    name: string;
    description?: string;
}

export interface AddSnippetInput {
    title: string;
    content: string;
    tags?: string[];
    position?: number;
}

export interface CreateCategoryInput {
    name: string;
    description?: string;
}

export interface CreateProductInput {
    name: string;
    categoryId: string;
    slug?: string;
    description?: string;
    priceText?: string;
    priceCents?: number;
    unit?: string;
    aliases?: string[];
    tags?: string[];
}

export interface CreateIntegrationInput {
    kind: string;
    config?: Record<string, unknown>;
    secrets?: Record<string, string>;
}

function segment(value: string): string {
    return encodeURIComponent(value);
}

function orgBase(orgId: string): string {
    return `/admin/v1/orgs/${segment(orgId)}`;
}

export async function createOrg(
    api: ApiClient,
    token: string,
    input: CreateOrgInput,
): Promise<CreatedOrg> {
    const body: Record<string, unknown> = { name: input.name };
    if (input.slug !== undefined) {
        body.slug = input.slug;
    }
    if (input.externalTenantId !== undefined && input.externalTenantId !== null) {
        body.external_tenant_id = input.externalTenantId;
    }
    return api.request<CreatedOrg>("POST", "/admin/v1/orgs", token, body);
}

export async function createDepartment(
    api: ApiClient,
    token: string,
    orgId: string,
    input: CreateDepartmentInput,
): Promise<JsonRecord> {
    const body: Record<string, unknown> = { name: input.name };
    if (input.description !== undefined) {
        body.description = input.description;
    }
    return api.request<JsonRecord>("POST", `${orgBase(orgId)}/departments`, token, body);
}

export async function setDepartmentMembers(
    api: ApiClient,
    token: string,
    orgId: string,
    departmentId: string,
    actorIds: string[],
): Promise<JsonRecord> {
    return api.request<JsonRecord>(
        "PUT",
        `${orgBase(orgId)}/departments/${segment(departmentId)}/members`,
        token,
        { actor_ids: actorIds },
    );
}

export async function createAgent(
    api: ApiClient,
    token: string,
    orgId: string,
    input: CreateAgentInput,
): Promise<JsonRecord> {
    const body: Record<string, unknown> = { name: input.name };
    if (input.slug !== undefined) {
        body.slug = input.slug;
    }
    if (input.departmentId !== undefined) {
        body.department = input.departmentId;
    }
    if (input.handoffDepartmentId !== undefined) {
        body.handoff_department = input.handoffDepartmentId;
    }
    if (input.description !== undefined) {
        body.description = input.description;
    }
    if (input.model !== undefined) {
        body.model = input.model;
    }
    if (input.provider !== undefined) {
        body.provider = input.provider;
    }
    return api.request<JsonRecord>("POST", `${orgBase(orgId)}/agents`, token, body);
}

export async function createKnowledgeGroup(
    api: ApiClient,
    token: string,
    orgId: string,
    input: CreateKnowledgeGroupInput,
): Promise<JsonRecord> {
    const body: Record<string, unknown> = { name: input.name };
    if (input.description !== undefined) {
        body.description = input.description;
    }
    return api.request<JsonRecord>("POST", `${orgBase(orgId)}/knowledge`, token, body);
}

export async function addSnippet(
    api: ApiClient,
    token: string,
    orgId: string,
    groupId: string,
    input: AddSnippetInput,
): Promise<JsonRecord> {
    const body: Record<string, unknown> = { title: input.title, content: input.content };
    if (input.tags !== undefined) {
        body.tags = input.tags;
    }
    if (input.position !== undefined) {
        body.position = input.position;
    }
    return api.request<JsonRecord>(
        "POST",
        `${orgBase(orgId)}/knowledge/${segment(groupId)}/items`,
        token,
        body,
    );
}

export async function linkGroup(
    api: ApiClient,
    token: string,
    orgId: string,
    agentId: string,
    groupId: string,
): Promise<JsonRecord> {
    return api.request<JsonRecord>(
        "POST",
        `${orgBase(orgId)}/agents/${segment(agentId)}/knowledge/${segment(groupId)}`,
        token,
    );
}

export async function createCategory(
    api: ApiClient,
    token: string,
    orgId: string,
    input: CreateCategoryInput,
): Promise<JsonRecord> {
    const body: Record<string, unknown> = { name: input.name };
    if (input.description !== undefined) {
        body.description = input.description;
    }
    return api.request<JsonRecord>("POST", `${orgBase(orgId)}/categories`, token, body);
}

export async function createProduct(
    api: ApiClient,
    token: string,
    orgId: string,
    input: CreateProductInput,
): Promise<JsonRecord> {
    const body: Record<string, unknown> = { name: input.name, category_id: input.categoryId };
    if (input.slug !== undefined) {
        body.slug = input.slug;
    }
    if (input.description !== undefined) {
        body.description = input.description;
    }
    if (input.priceText !== undefined) {
        body.price_text = input.priceText;
    }
    if (input.priceCents !== undefined) {
        body.price_cents = input.priceCents;
    }
    if (input.unit !== undefined) {
        body.unit = input.unit;
    }
    if (input.aliases !== undefined) {
        body.aliases = input.aliases;
    }
    if (input.tags !== undefined) {
        body.tags = input.tags;
    }
    return api.request<JsonRecord>("POST", `${orgBase(orgId)}/products`, token, body);
}

export async function createOrgToken(
    api: ApiClient,
    token: string,
    orgId: string,
    input: { label: string },
): Promise<OrgTokenCreated> {
    return api.request<OrgTokenCreated>("POST", `${orgBase(orgId)}/tokens`, token, {
        label: input.label,
    });
}

export async function createIntegration(
    api: ApiClient,
    token: string,
    orgId: string,
    agentId: string,
    input: CreateIntegrationInput,
): Promise<JsonRecord> {
    const body: Record<string, unknown> = { kind: input.kind };
    if (input.config !== undefined) {
        body.config_json = input.config;
    }
    if (input.secrets !== undefined) {
        body.secrets = input.secrets;
    }
    return api.request<JsonRecord>(
        "POST",
        `${orgBase(orgId)}/agents/${segment(agentId)}/integrations`,
        token,
        body,
    );
}

export async function createDepartmentInvite(
    api: ApiClient,
    token: string,
    orgId: string,
    departmentId: string,
    input: { actorId: string },
): Promise<JsonRecord> {
    return api.request<JsonRecord>(
        "POST",
        `${orgBase(orgId)}/departments/${segment(departmentId)}/invites`,
        token,
        { actor_id: input.actorId },
    );
}
