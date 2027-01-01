import { randomInt, randomUUID } from "node:crypto";
import { expect } from "@playwright/test";
import type { ApiClient } from "../harness/api";
import { createAgent, createDepartment, createOrg, setDepartmentMembers, type JsonRecord } from "../harness/seed";
import type { E2eUser } from "../stubs/identity";
import type { NumberCheckFailureRule } from "../stubs/evolution";
import { generateSubscriptionKeys, type SubscriptionKeys } from "../stubs/push";
import { enabledToolsBody } from "./agents";
import type { E2eOrg, IdentityClient, PushSinkClient, SinkClient } from "./index";

export interface OwnersStack {
    baseUrl: string;
    globalToken: string;
    api: ApiClient;
}

export interface OrgIntegrationRecord extends JsonRecord {
    id: string;
    agent_id: string | null;
    owner_kind?: string;
    owner_actor_id?: string | null;
    kind: string;
    status: string;
    connection_state: string;
    version: number;
    configuration?: Record<string, unknown> | null;
}

export interface ConversationRecord extends JsonRecord {
    id: string;
    status: string;
    assignee_id?: string | null;
    agent_id?: string | null;
    integration_id?: string | null;
    channel_owner_actor_id?: string | null;
    target_department_id?: string | null;
    external_peer?: string;
    version?: number;
}

export interface ConnectedLine {
    integration: OrgIntegrationRecord;
    instance: string;
    phone: string;
}

export interface LineOptions {
    instance?: string;
    phone?: string;
    ownerActorId?: string | null;
    agentId?: string | null;
    departmentId?: string | null;
}

export async function setSinkOwner(
    sink: SinkClient,
    instance: string,
    phone: string,
): Promise<void> {
    if (sink.setOwnerNumber === undefined) {
        throw new Error("the evolution sink client has no owner number control");
    }
    await sink.setOwnerNumber(instance, phone);
}

export async function setUnknownNumbers(
    sink: SinkClient,
    instance: string,
    numbers: string[],
): Promise<void> {
    if (sink.setUnknownNumbers === undefined) {
        throw new Error("the evolution sink client has no unknown numbers control");
    }
    await sink.setUnknownNumbers(instance, numbers);
}

export async function failNumberCheck(
    sink: SinkClient,
    instance: string,
    rule: NumberCheckFailureRule,
): Promise<void> {
    if (sink.failNumberCheck === undefined) {
        throw new Error("the evolution sink client has no number check failure control");
    }
    await sink.failNumberCheck(instance, rule);
}

export async function clearNumberCheckFailures(sink: SinkClient, instance: string): Promise<void> {
    if (sink.clearNumberCheckFailures === undefined) {
        throw new Error("the evolution sink client has no number check failure control");
    }
    await sink.clearNumberCheckFailures(instance);
}

export function uniquePhone(): string {
    return `55${randomInt(11, 99)}9${randomInt(10000000, 99999999)}`;
}

export function uniqueJid(): string {
    return `55${randomInt(11, 99)}9${randomInt(10000000, 99999999)}@s.whatsapp.net`;
}

export function uniqueInstance(prefix: string): string {
    return `${prefix}-${randomUUID().slice(0, 8)}`;
}

export function effectiveInstanceName(integration: OrgIntegrationRecord): string {
    const configured = integration.configuration?.["evolution_instance_name"];
    if (typeof configured === "string" && configured.trim() !== "") {
        return configured.trim();
    }
    return `poph-${integration.id.replace(/-/g, "").toLowerCase()}`;
}

export async function createOwnersOrg(
    stack: OwnersStack,
    label: string,
): Promise<{ org: E2eOrg; department: JsonRecord }> {
    const suffix = randomUUID().slice(0, 8);
    const unique = `e2e-own-${label}-${suffix}`;
    const created = await createOrg(stack.api, stack.globalToken, {
        name: `E2E owners ${label} ${suffix}`,
        slug: unique,
        externalTenantId: unique,
    });
    const org: E2eOrg = {
        id: created.id,
        name: created.name ?? `E2E owners ${label} ${suffix}`,
        slug: created.slug ?? unique,
        tenant: created.external_tenant_id ?? unique,
        token: stack.globalToken,
        api: stack.api,
    };
    const department = await createDepartment(stack.api, stack.globalToken, org.id, {
        name: `Owners Dept ${label} ${suffix}`,
    });
    return { org, department };
}

export async function addDepartmentMembers(
    stack: OwnersStack,
    org: E2eOrg,
    departmentId: string,
    actorIds: string[],
): Promise<void> {
    await setDepartmentMembers(stack.api, stack.globalToken, org.id, departmentId, actorIds);
}

export async function seedOwnersAssistant(
    stack: OwnersStack,
    org: E2eOrg,
    departmentId: string,
    label: string,
): Promise<JsonRecord> {
    const suffix = randomUUID().slice(0, 8);
    const name = `Owners Agent ${label} ${suffix}`;
    const agent = await createAgent(stack.api, stack.globalToken, org.id, {
        name,
        slug: `e2e-own-agent-${suffix}`,
        departmentId,
    });
    await stack.api.request(
        "POST",
        `/admin/v1/orgs/${org.id}/agents/${agent.id}/instructions`,
        stack.globalToken,
        enabledToolsBody(name),
    );
    return agent;
}

export async function createOrgIntegration(
    stack: OwnersStack,
    org: E2eOrg,
    body: Record<string, unknown>,
): Promise<OrgIntegrationRecord> {
    return stack.api.request<OrgIntegrationRecord>(
        "POST",
        `/admin/v1/orgs/${org.id}/integrations`,
        stack.globalToken,
        body,
    );
}

export async function getOrgIntegration(
    stack: OwnersStack,
    org: E2eOrg,
    integrationId: string,
): Promise<OrgIntegrationRecord> {
    return stack.api.request<OrgIntegrationRecord>(
        "GET",
        `/admin/v1/orgs/${org.id}/integrations/${encodeURIComponent(integrationId)}`,
        stack.globalToken,
    );
}

export async function listOrgIntegrations(
    stack: OwnersStack,
    org: E2eOrg,
    owner?: string,
): Promise<OrgIntegrationRecord[]> {
    const query = new URLSearchParams({ limit: "200" });
    if (owner !== undefined) {
        query.set("owner_actor_id", owner);
    }
    const page = await stack.api.request<{ items: OrgIntegrationRecord[] }>(
        "GET",
        `/admin/v1/orgs/${org.id}/integrations?${query.toString()}`,
        stack.globalToken,
    );
    return page.items;
}

export async function readLineState(
    stack: OwnersStack,
    org: E2eOrg,
    integrationId: string,
): Promise<{ connection_state: string; phone?: string | null; state?: string }> {
    return stack.api.request(
        "GET",
        `/admin/v1/orgs/${org.id}/integrations/${encodeURIComponent(integrationId)}/whatsapp/state`,
        stack.globalToken,
    );
}

export async function connectLine(
    stack: OwnersStack,
    org: E2eOrg,
    sink: SinkClient,
    options: LineOptions & { label: string },
): Promise<ConnectedLine> {
    const instance = options.instance ?? uniqueInstance(options.label);
    const phone = options.phone ?? uniquePhone();
    const payload: Record<string, unknown> = {
        kind: "whatsapp",
        status: "active",
        config_json: { evolution_instance_name: instance },
    };
    if (options.ownerActorId !== undefined && options.ownerActorId !== null) {
        payload.owner_actor_id = options.ownerActorId;
    }
    if (options.agentId !== undefined) {
        payload.agent_id = options.agentId;
    }
    if (options.departmentId !== undefined && options.departmentId !== null) {
        payload.config_json = {
            evolution_instance_name: instance,
            department_id: options.departmentId,
        };
    }
    let integration = await createOrgIntegration(stack, org, payload);
    const version = typeof integration.version === "number" ? integration.version : 1;
    if (sink.setOwnerNumber === undefined) {
        throw new Error("the evolution sink client has no owner number control");
    }
    await sink.setOwnerNumber(instance, phone);
    const paired = await fetch(
        `${stack.baseUrl}/admin/v1/orgs/${org.id}/integrations/${encodeURIComponent(integration.id)}/whatsapp/qrcode`,
        {
            method: "POST",
            headers: {
                authorization: `Bearer ${stack.globalToken}`,
                "content-type": "application/json",
                "if-match": String(version),
            },
            body: JSON.stringify({}),
            signal: AbortSignal.timeout(60_000),
        },
    );
    const pairedText = await paired.text();
    expect(paired.status, pairedText).toBe(200);
    await sink.open(instance);
    await expect
        .poll(
            async () => {
                const state = await readLineState(stack, org, integration.id);
                return state.connection_state;
            },
            { timeout: 60_000 },
        )
        .toBe("connected");
    await expect
        .poll(
            async () => {
                integration = await getOrgIntegration(stack, org, integration.id);
                const config = integration.configuration ?? {};
                const stored = config["phone"];
                return typeof stored === "string" ? stored.replace(/\D/g, "") : "";
            },
            { timeout: 30_000 },
        )
        .toBe(phone);
    return { integration, instance, phone };
}

export async function listConversations(
    stack: OwnersStack,
    org: E2eOrg,
    query: Record<string, string> = {},
    token: string = stack.globalToken,
): Promise<ConversationRecord[]> {
    const parameters = new URLSearchParams({ limit: "200", ...query });
    const page = await stack.api.request<{ items: ConversationRecord[] }>(
        "GET",
        `/admin/v1/orgs/${org.id}/conversations?${parameters.toString()}`,
        token,
    );
    return page.items;
}

export async function getConversation(
    stack: OwnersStack,
    org: E2eOrg,
    conversationId: string,
    token: string = stack.globalToken,
): Promise<ConversationRecord> {
    return stack.api.request<ConversationRecord>(
        "GET",
        `/admin/v1/orgs/${org.id}/conversations/${encodeURIComponent(conversationId)}`,
        token,
    );
}

export async function listTurns(
    stack: OwnersStack,
    org: E2eOrg,
    conversationId: string,
    token: string = stack.globalToken,
): Promise<unknown[]> {
    const page = await stack.api.request<{ items: unknown[] }>(
        "GET",
        `/admin/v1/orgs/${org.id}/conversations/${encodeURIComponent(conversationId)}/turns?limit=200`,
        token,
    );
    return page.items;
}

export async function listMessages(
    stack: OwnersStack,
    org: E2eOrg,
    conversationId: string,
    token: string = stack.globalToken,
): Promise<Array<JsonRecord & { direction?: string; origin?: string; text?: string }>> {
    const page = await stack.api.request<{
        items: Array<JsonRecord & { direction?: string; origin?: string; text?: string }>;
    }>(
        "GET",
        `/admin/v1/orgs/${org.id}/conversations/${encodeURIComponent(conversationId)}/messages?limit=200`,
        token,
    );
    return page.items;
}

export async function waitForConversation(
    stack: OwnersStack,
    org: E2eOrg,
    predicate: (conversation: ConversationRecord) => boolean,
    timeout = 30_000,
    token: string = stack.globalToken,
): Promise<ConversationRecord> {
    let found: ConversationRecord | null = null;
    await expect
        .poll(
            async () => {
                const items = await listConversations(stack, org, {}, token);
                found = items.find(predicate) ?? null;
                return found !== null;
            },
            { timeout },
        )
        .toBe(true);
    if (found === null) {
        throw new Error("conversation was not found");
    }
    return found;
}

export function mintActorToken(
    identity: IdentityClient,
    org: E2eOrg,
    user: E2eUser,
    extraRoles?: string[],
): Promise<string> {
    return identity.mint(user, {
        org_id: org.tenant,
        roles: extraRoles ?? [...user.roles],
    });
}

export async function registerPushSubscriptionViaApi(
    stack: OwnersStack,
    org: E2eOrg,
    token: string,
    endpoint: string,
    keys: SubscriptionKeys = generateSubscriptionKeys(),
): Promise<{ id: string; endpoint: string; actor_id: string }> {
    return stack.api.request(
        "POST",
        `/admin/v1/orgs/${org.id}/push/subscriptions`,
        token,
        { endpoint, keys: { p256dh: keys.p256dh, auth: keys.auth } },
    );
}

export async function readPushKey(
    stack: OwnersStack,
    org: E2eOrg,
): Promise<{ enabled: boolean; public_key: string | null }> {
    return stack.api.request(
        "GET",
        `/admin/v1/orgs/${org.id}/push/key`,
        stack.globalToken,
    );
}

export async function offboardActor(
    stack: OwnersStack,
    identity: IdentityClient,
    org: E2eOrg,
    actorUser: E2eUser,
    actorId: string,
): Promise<{ status: number; body: JsonRecord; text: string }> {
    const token = await identity.mint(actorUser, {
        org_id: org.tenant,
        roles: [],
        scope: ["poph:actor-offboard"],
    });
    const response = await fetch(`${stack.baseUrl}/v1/internal/actors/offboard`, {
        method: "POST",
        headers: {
            accept: "application/json",
            authorization: `Bearer ${token}`,
            "content-type": "application/json",
        },
        body: JSON.stringify({
            event_id: `offboard-${randomUUID()}`,
            actor_id: actorId,
            cutoff: new Date(Date.now() - 5_000).toISOString(),
        }),
        signal: AbortSignal.timeout(60_000),
    });
    const text = await response.text();
    let body: JsonRecord = { id: "" };
    try {
        const parsed = JSON.parse(text) as unknown;
        if (parsed !== null && typeof parsed === "object" && !Array.isArray(parsed)) {
            body = parsed as JsonRecord;
        }
    } catch {
        body = { id: "", raw: text };
    }
    return { status: response.status, body, text };
}

export async function pushSinkEndpoint(pushSink: PushSinkClient, name: string): Promise<string> {
    return `${pushSink.url.replace(/\/+$/, "")}/push/${name}-${randomUUID().slice(0, 8)}`;
}
