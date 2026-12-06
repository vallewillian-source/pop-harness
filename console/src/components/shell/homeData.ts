import { useCallback, useEffect, useRef, useState } from "react";
import { getOrg } from "../../api/orgs";
import { listAgents, type Agent } from "../../api/agents";
import { listGroups, type KnowledgeGroup } from "../../api/knowledge";
import { listProducts, type Product } from "../../api/products";
import { listIntegrations, type Integration } from "../../api/integrations";
import {
    listTestConversations,
    type TestConversation,
} from "../../api/testChat";
import { listConversations, type InboxConversation } from "../../api/inbox";
import { listStructure, type Department } from "../../api/structure";
import { readInstructions, type Instructions } from "../../api/instructions";
import type { Org } from "../../api/client";

export const HOME_ACTIVITY_LIMIT = 3;

export type HomeData = {
    org: Org;
    agents: Agent[];
    groups: KnowledgeGroup[];
    products: Product[];
    integrations: Record<string, Integration[]>;
    tests: Record<string, TestConversation[]>;
    instructions: Record<string, Instructions | null>;
    conversations: InboxConversation[];
    departments: Department[];
};

export type HomeCounts = {
    agents: number;
    knowledge: number;
    channels: number;
};

export type HomeStepId = "company" | "assistant" | "channel" | "test";

export type HomeReadiness = {
    activeAgents: number;
    aiConnected: boolean;
    channelConnected: boolean;
    testDone: boolean;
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
    subject?: string;
    messageCount?: number;
    conversationId?: string;
    departmentName?: string;
    clientName?: string;
};

export function homeCounts(data: HomeData | null): HomeCounts {
    if (!data) return { agents: 0, knowledge: 0, channels: 0 };
    let channels = 0;
    for (const list of Object.values(data.integrations)) {
        channels += list.filter((item) => integrationConnected(item)).length;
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
    for (const list of Object.values(data.integrations)) {
        const found = list.find((item) => item.kind === "whatsapp");
        if (found) return found;
    }
    return null;
}

export function homeReadiness(data: HomeData | null): HomeReadiness {
    const empty: HomeReadiness = {
        activeAgents: 0,
        aiConnected: false,
        channelConnected: false,
        testDone: false,
        done: { company: false, assistant: false, channel: false, test: false },
        pending: ["company", "assistant", "channel", "test"],
    };
    if (!data) return empty;
    const activeAgents = data.agents.filter((agent) => agent.status === "active").length;
    const aiConnected = data.agents.some(
        (agent) => Boolean(agent.provider) && Boolean(agent.model),
    );
    const channelConnected = Object.values(data.integrations).some((list) =>
        list.some((item) => item.kind === "whatsapp" && integrationConnected(item)),
    );
    const testDone = Object.values(data.tests).some((list) =>
        list.some((item) => item.message_count > 0 || item.last_message_at !== null),
    );
    const done: Record<HomeStepId, boolean> = {
        company: true,
        assistant: data.agents.length > 0,
        channel: channelConnected,
        test: testDone,
    };
    const pending = (Object.keys(done) as HomeStepId[]).filter((step) => !done[step]);
    return { activeAgents, aiConnected, channelConnected, testDone, done, pending };
}

export function homeActivities(data: HomeData | null): HomeActivity[] {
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
        for (const integration of data.integrations[agent.id] ?? []) {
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
    return typeof value === "string" ? value : undefined;
}

const CACHE_MS = 15_000;
const values = new Map<string, { data: HomeData; at: number }>();
const pending = new Map<string, Promise<HomeData>>();

async function loadHome(orgId: string): Promise<HomeData> {
    const org = await getOrg(orgId);
    const agents = await listAgents(orgId);
    const [groups, products, conversations, departments] = await Promise.all([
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
    ]);
    const integrations: Record<string, Integration[]> = {};
    const tests: Record<string, TestConversation[]> = {};
    const instructions: Record<string, Instructions | null> = {};
    await Promise.all(
        agents.map(async (agent) => {
            const [list, conversations, doc] = await Promise.all([
                listIntegrations(orgId, agent.id).catch(() => [] as Integration[]),
                listTestConversations(orgId, agent.id).then(
                    (result) => result.items,
                    () => [] as TestConversation[],
                ),
                readInstructions(orgId, agent.id).catch(() => null),
            ]);
            integrations[agent.id] = list;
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

    const reload = useCallback(() => {
        invalidateHomeData(orgId);
        setTick((value) => value + 1);
    }, [orgId]);

    return { data, loading, error, updatedAt, reload };
}
