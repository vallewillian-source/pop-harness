import { useCallback, useEffect, useRef, useState } from "react";
import { getOrg } from "../../api/orgs";
import { listAgents, patchAgentsAvatars, type Agent } from "../../api/agents";
import { ORG_EVENT_AGENT_AVATAR, parseAgentAvatarEvent } from "../../api/events";
import { invalidateAgentAvatar } from "../../api/agentAvatars";
import { useOrgEvents } from "../../hooks/useOrgEvents";
import { listGroups, type KnowledgeGroup } from "../../api/knowledge";
import { listProducts, type Product } from "../../api/products";
import { listOrgIntegrations, type Integration } from "../../api/integrations";
import {
    listTestConversations,
    type TestConversation,
} from "../../api/testChat";
import { listConversations, type InboxConversation } from "../../api/inbox";
import { listStructure, type Department } from "../../api/structure";
import { readInstructions, type Instructions } from "../../api/instructions";
import { getCapabilities, type Capabilities } from "../../api/capabilities";
import { request, type Org } from "../../api/client";
import { formatPhone } from "../../i18n/format";
import { translate } from "../../i18n";
import { personNameFallback } from "../../api/people";

export const HOME_ACTIVITY_LIMIT = 3;

export type HomeData = {
    org: Org;
    agents: Agent[];
    groups: KnowledgeGroup[];
    products: Product[];
    integrations: Integration[];
    tests: Record<string, TestConversation[]>;
    instructions: Record<string, Instructions | null>;
    conversations: InboxConversation[];
    departments: Department[];
    capabilities?: Capabilities | null;
    latestRealTurnState?: string | null;
};

export type HomeCounts = {
    agents: number;
    knowledge: number;
    channels: number;
};

export type HomeStepId = "company" | "assistant" | "knowledge" | "channel" | "test";

export const HOME_STEP_ORDER: HomeStepId[] = [
    "company",
    "assistant",
    "knowledge",
    "channel",
    "test",
];

export type HomeReadiness = {
    activeAgents: number;
    aiConfigured: boolean;
    aiConnected: boolean;
    channelConnected: boolean;
    testDone: boolean;
    latestTestFailed: boolean;
    done: Record<HomeStepId, boolean>;
    pending: HomeStepId[];
};

export type HomeActivityKind =
    | "test"
    | "knowledge"
    | "channel"
    | "agent"
    | "product"
    | "company"
    | "conversation";

export type HomeActivity = {
    id: string;
    kind: HomeActivityKind;
    at: number;
    agentId?: string;
    agentName?: string;
    memberActorId?: string;
    subject?: string;
    messageCount?: number;
    conversationId?: string;
    departmentName?: string;
    clientName?: string;
};

export type IntegrationOwnerKind = "agent" | "member" | "none";

export function integrationOwnerKind(item: Integration): IntegrationOwnerKind {
    const declared = item.owner_kind;
    if (declared === "agent" || declared === "member" || declared === "none") return declared;
    const ownerId = typeof item.owner_actor_id === "string" ? item.owner_actor_id.trim() : "";
    if (ownerId !== "") return "member";
    return item.agent_id === null || item.agent_id === undefined || item.agent_id.trim() === ""
        ? "none"
        : "agent";
}

export function memberOwnerActorId(item: Integration): string | null {
    if (integrationOwnerKind(item) !== "member") return null;
    const ownerId = typeof item.owner_actor_id === "string" ? item.owner_actor_id.trim() : "";
    return ownerId === "" ? null : ownerId;
}

export function homeCounts(data: HomeData | null): HomeCounts {
    if (!data) return { agents: 0, knowledge: 0, channels: 0 };
    let channels = 0;
    for (const item of data.integrations) {
        if (integrationConnected(item)) channels += 1;
    }
    return {
        agents: data.agents.length,
        knowledge: data.groups.length,
        channels,
    };
}

function integrationConnected(item: Integration): boolean {
    return item.status === "active" && item.connection_state === "connected";
}

export function whatsappIntegration(data: HomeData): Integration | null {
    return data.integrations.find((item) => item.kind === "whatsapp") ?? null;
}

export function homeReadiness(data: HomeData | null): HomeReadiness {
    const empty: HomeReadiness = {
        activeAgents: 0,
        aiConfigured: false,
        aiConnected: false,
        channelConnected: false,
        testDone: false,
        latestTestFailed: false,
        done: { company: false, assistant: false, knowledge: false, channel: false, test: false },
        pending: [...HOME_STEP_ORDER],
    };
    if (!data) return empty;
    const activeAgents = data.agents.filter((agent) => agent.status === "active").length;
    const aiConfigured = data.capabilities?.llm.configured === true;
    const channelConnected = data.integrations.some(
        (item) => item.kind === "whatsapp" && integrationConnected(item),
    );
    const allTests = Object.values(data.tests).flat();
    const testDone = allTests.some((item) => (item.answered_turns ?? 0) > 0);
    const latestTestFailed = latestTestState(allTests) === "failed";
    const aiConnected =
        aiConfigured && (testDone || data.latestRealTurnState === "done");
    const done: Record<HomeStepId, boolean> = {
        company: true,
        assistant: data.agents.length > 0,
        knowledge: data.groups.length > 0,
        channel: channelConnected,
        test: testDone,
    };
    const pending = HOME_STEP_ORDER.filter((step) => !done[step]);
    return {
        activeAgents,
        aiConfigured,
        aiConnected,
        channelConnected,
        testDone,
        latestTestFailed,
        done,
        pending,
    };
}

function latestTestState(tests: TestConversation[]): string | null {
    let latest: TestConversation | null = null;
    let latestAt = -1;
    for (const test of tests) {
        if (test.last_turn_state === null || test.last_turn_state === undefined) continue;
        const at = test.last_message_at ?? test.updated_at;
        if (at > latestAt) {
            latestAt = at;
            latest = test;
        }
    }
    return latest?.last_turn_state ?? null;
}

export function homeActivities(
    data: HomeData | null,
    t: typeof translate = translate,
    memberName: (actorId: string) => string = personNameFallback,
): HomeActivity[] {
    if (!data) return [];
    const events: HomeActivity[] = [];
    const departmentNames = new Map(
        data.departments.map((department) => [department.id, department.name]),
    );
    for (const conversation of data.conversations) {
        if (conversation.status !== "transferred") continue;
        const clientName = conversation.client_name?.trim();
        const agentName = conversation.agent_name ?? conversation.agent?.name ?? undefined;
        events.push({
            id: `conversation-${conversation.id}`,
            kind: "conversation",
            at:
                conversation.transferred_at ??
                conversation.last_message_at ??
                conversation.updated_at,
            conversationId: conversation.id,
            departmentName:
                conversation.target_department_id === null
                    ? undefined
                    : departmentNames.get(conversation.target_department_id),
            clientName: clientName === "" ? undefined : clientName,
            agentName: agentName?.trim() === "" ? undefined : agentName,
        });
    }
    const byAgent = new Map<string, Integration[]>();
    const assistantLess: Integration[] = [];
    const memberOwned: Integration[] = [];
    for (const integration of data.integrations) {
        if (memberOwnerActorId(integration) !== null) {
            memberOwned.push(integration);
            continue;
        }
        const agentId = integration.agent_id;
        if (agentId === null || agentId === undefined) {
            assistantLess.push(integration);
            continue;
        }
        const list = byAgent.get(agentId);
        if (list === undefined) byAgent.set(agentId, [integration]);
        else list.push(integration);
    }
    for (const agent of data.agents) {
        const tests = data.tests[agent.id] ?? [];
        for (const test of tests) {
            events.push({
                id: `test-${test.id}`,
                kind: "test",
                at: test.last_message_at ?? test.updated_at,
                agentId: agent.id,
                agentName: agent.name,
                messageCount: test.message_count,
            });
        }
        const instructions = data.instructions[agent.id];
        if (instructions) {
            events.push({
                id: `agent-${agent.id}`,
                kind: "agent",
                at: instructions.updated_at,
                agentId: agent.id,
                agentName: agent.name,
                subject: agent.name,
            });
        }
        for (const integration of byAgent.get(agent.id) ?? []) {
            if (integration.kind !== "whatsapp" || !integrationConnected(integration)) continue;
            events.push({
                id: `channel-${integration.id}`,
                kind: "channel",
                at: agent.updated_at,
                agentId: agent.id,
                agentName: agent.name,
                subject: integrationPhone(integration),
            });
        }
    }
    for (const integration of assistantLess) {
        if (integration.kind !== "whatsapp" || !integrationConnected(integration)) continue;
        events.push({
            id: `channel-${integration.id}`,
            kind: "channel",
            at: data.org.updated_at,
            agentName: t("home.channelNoAssistant"),
            subject: integrationPhone(integration),
        });
    }
    for (const integration of memberOwned) {
        if (integration.kind !== "whatsapp" || !integrationConnected(integration)) continue;
        const actorId = memberOwnerActorId(integration);
        if (actorId === null) continue;
        const resolved = memberName(actorId).trim();
        events.push({
            id: `channel-${integration.id}`,
            kind: "channel",
            at: data.org.updated_at,
            agentName: resolved !== "" ? resolved : personNameFallback(actorId),
            memberActorId: actorId,
            subject: integrationPhone(integration),
        });
    }
    for (const group of data.groups) {
        events.push({
            id: `knowledge-${group.id}`,
            kind: "knowledge",
            at: group.updated_at,
            subject: group.name,
        });
    }
    for (const product of data.products) {
        events.push({
            id: `product-${product.id}`,
            kind: "product",
            at: product.updated_at,
            subject: product.name,
        });
    }
    events.push({
        id: `company-${data.org.id}`,
        kind: "company",
        at: data.org.updated_at,
        subject: data.org.name,
    });
    return events.sort((a, b) => b.at - a.at).slice(0, HOME_ACTIVITY_LIMIT);
}

export function integrationPhone(item: Integration): string | undefined {
    const config = item.configuration;
    if (!config || typeof config !== "object") return undefined;
    const value = config["phone"] ?? config["telefone"] ?? config["number"];
    return typeof value === "string" ? formatPhone(value) : undefined;
}

const CACHE_MS = 15_000;
const values = new Map<string, { data: HomeData; at: number }>();
const pending = new Map<string, Promise<HomeData>>();
const subscribers = new Set<(orgId: string) => void>();

type ConversationTurnListItem = {
    state: string;
    error: string | null;
};

async function fetchLatestRealTurnState(orgId: string): Promise<string | null> {
    const page = await listConversations(orgId, { sort: "recent", limit: 5 });
    const real = page.items.find(
        (item) => item.channel !== "test" && item.channel !== "internal",
    );
    if (real === undefined) return null;
    const turns = await request<{
        items: ConversationTurnListItem[];
        next_cursor: string | null;
    }>(
        `/admin/v1/orgs/${encodeURIComponent(orgId)}/conversations/${encodeURIComponent(real.id)}/turns?limit=200`,
    );
    if (turns.next_cursor !== null || turns.items.length === 0) return null;
    const last = turns.items[turns.items.length - 1];
    if (last === undefined) return null;
    return last.error === null ? last.state : "failed";
}

async function loadHome(orgId: string): Promise<HomeData> {
    const org = await getOrg(orgId);
    const agents = await listAgents(orgId);
    const [
        groups,
        products,
        conversations,
        departments,
        capabilities,
        latestRealTurnState,
        integrations,
    ] = await Promise.all([
        listGroups(orgId).catch(() => [] as KnowledgeGroup[]),
        listProducts(orgId).catch(() => [] as Product[]),
        listConversations(orgId, {
            status: "transferred",
            sort: "recent",
            limit: 20,
        })
            .then((page) => page.items)
            .catch(() => [] as InboxConversation[]),
        listStructure("department", orgId)
            .then((items) => items as Department[])
            .catch(() => [] as Department[]),
        getCapabilities(orgId).catch(() => null),
        fetchLatestRealTurnState(orgId).catch(() => null),
        listOrgIntegrations(orgId).catch(() => [] as Integration[]),
    ]);
    const tests: Record<string, TestConversation[]> = {};
    const instructions: Record<string, Instructions | null> = {};
    await Promise.all(
        agents.map(async (agent) => {
            const [conversations, doc] = await Promise.all([
                listTestConversations(orgId, agent.id).then(
                    (result) => result.items,
                    () => [] as TestConversation[],
                ),
                readInstructions(orgId, agent.id).catch(() => null),
            ]);
            tests[agent.id] = conversations;
            instructions[agent.id] = doc;
        }),
    );
    return {
        org,
        agents,
        groups,
        products,
        integrations,
        tests,
        instructions,
        conversations,
        departments,
        capabilities,
        latestRealTurnState,
    };
}

export function homeData(orgId: string): Promise<HomeData> {
    const cached = values.get(orgId);
    if (cached && Date.now() - cached.at < CACHE_MS) return Promise.resolve(cached.data);
    const running = pending.get(orgId);
    if (running) return running;
    const request = loadHome(orgId)
        .then((data) => {
            values.set(orgId, { data, at: Date.now() });
            return data;
        })
        .finally(() => {
            pending.delete(orgId);
        });
    pending.set(orgId, request);
    return request;
}

export function patchHomeAgentAvatar(
    orgId: string,
    agentId: string,
    version: string | null,
    borderColor: string | null,
): boolean {
    const cached = values.get(orgId);
    if (cached === undefined) return false;
    const agents = patchAgentsAvatars(cached.data.agents, agentId, version, borderColor);
    if (agents === cached.data.agents) return false;
    values.set(orgId, { data: { ...cached.data, agents }, at: cached.at });
    for (const listener of [...subscribers]) listener(orgId);
    return true;
}

export function invalidateHomeData(orgId?: string): void {
    if (orgId) {
        values.delete(orgId);
        pending.delete(orgId);
        return;
    }
    values.clear();
    pending.clear();
}

export type UseHomeData = {
    data: HomeData | null;
    loading: boolean;
    error: unknown;
    updatedAt: Date | null;
    reload: () => void;
};

export function useHomeData(orgId: string): UseHomeData {
    const [data, setData] = useState<HomeData | null>(
        () => values.get(orgId)?.data ?? null,
    );
    const [loading, setLoading] = useState(data === null);
    const [error, setError] = useState<unknown>(null);
    const [updatedAt, setUpdatedAt] = useState<Date | null>(
        () => (values.has(orgId) ? new Date(values.get(orgId)!.at) : null),
    );
    const alive = useRef(true);
    const [tick, setTick] = useState(0);

    useEffect(() => {
        alive.current = true;
        return () => {
            alive.current = false;
        };
    }, []);

    useEffect(() => {
        if (!orgId) return;
        let current = true;
        const cached = values.get(orgId)?.data ?? null;
        setData(cached);
        setLoading(cached === null);
        setError(null);
        homeData(orgId)
            .then((result) => {
                if (!current || !alive.current) return;
                setData(result);
                setUpdatedAt(new Date());
                setLoading(false);
            })
            .catch((failure: unknown) => {
                if (!current || !alive.current) return;
                setError(failure);
                setLoading(false);
            });
        return () => {
            current = false;
        };
    }, [orgId, tick]);

    useEffect(() => {
        if (!orgId) return;
        const listener = (changedOrgId: string) => {
            if (changedOrgId !== orgId) return;
            const cached = values.get(orgId);
            if (cached !== undefined) setData(cached.data);
        };
        subscribers.add(listener);
        return () => {
            subscribers.delete(listener);
        };
    }, [orgId]);

    useOrgEvents(orgId || null, {
        loadUnread: false,
        onEvent: (event) => {
            if (event.kind !== ORG_EVENT_AGENT_AVATAR) return;
            const ref = parseAgentAvatarEvent(event);
            if (ref === null) return;
            invalidateAgentAvatar(orgId, ref.agentId);
            patchHomeAgentAvatar(orgId, ref.agentId, ref.avatarVersion, ref.avatarBorderColor);
        },
    });

    const reload = useCallback(() => {
        invalidateHomeData(orgId);
        setTick((value) => value + 1);
    }, [orgId]);

    return { data, loading, error, updatedAt, reload };
}
