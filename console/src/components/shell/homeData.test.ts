import { describe, expect, it } from "vitest";
import type { Agente } from "../../api/agents";
import type { Integracao } from "../../api/integrations";
import type { KnowledgeGroup } from "../../api/knowledge";
import type { Product } from "../../api/products";
import type { TestConversation } from "../../api/testChat";
import type { Org } from "../../api/client";
import {
    homeActivities,
    homeCounts,
    homeReadiness,
    integrationPhone,
    type HomeData,
} from "./homeData";

const NOW = 1_800_000_000_000;

const org = {
    id: "org-1",
    name: "Clínica Aurora",
    slug: "clinica-aurora",
    status: "active",
    config: {},
    version: 1,
    created_at: NOW - 5000,
    updated_at: NOW - 4000,
} as Org;

const agent = {
    id: "agent-1",
    org_id: org.id,
    name: "Bia Atendente",
    slug: "bia-atendente",
    description: "Atende dúvidas e agenda",
    status: "active",
    provider: "antigravity2api",
    model: "gemini",
    default_department_id: null,
    human_handoff_department_id: null,
    version: 1,
    created_at: NOW - 3000,
    updated_at: NOW - 2000,
} as Agente;

const group = {
    id: "group-1",
    org_id: org.id,
    name: "Políticas e horários",
    description: "",
    status: "active",
    version: 1,
    created_at: NOW - 3000,
    updated_at: NOW - 1000,
} as KnowledgeGroup;

const product = {
    id: "product-1",
    org_id: org.id,
    name: "Plano Essencial",
    description: "",
    status: "active",
    version: 1,
    created_at: NOW - 3000,
    updated_at: NOW - 1500,
} as Product;

const conversation = {
    id: "conversation-1",
    org_id: org.id,
    agent_id: agent.id,
    channel: "test",
    status: "open",
    summary: null,
    version: 1,
    message_count: 2,
    created_at: NOW - 1000,
    updated_at: NOW - 900,
    last_message_at: NOW - 900,
} as TestConversation;

function integration(overrides: Partial<Integracao>): Integracao {
    return {
        id: "integration-1",
        kind: "whatsapp",
        status: "active",
        connection_state: "connected",
        version: 1,
        "tem_segredo": false,
        ...overrides,
    } as Integracao;
}

function data(overrides: Partial<HomeData> = {}): HomeData {
    return {
        org,
        agents: [agent],
        groups: [group],
        products: [product],
        integrations: { [agent.id]: [integration({})] },
        tests: { [agent.id]: [conversation] },
        instructions: { [agent.id]: null },
        ...overrides,
    };
}

describe("homeCounts", () => {
    it("counts agents, groups and only connected channels", () => {
        const value = data({
            integrations: {
                [agent.id]: [
                    integration({ id: "a" }),
                    integration({ id: "b", kind: "site", connection_state: "disconnected" }),
                ],
            },
        });
        expect(homeCounts(value)).toEqual({ agents: 1, knowledge: 1, channels: 1 });
    });

    it("is zero without data", () => {
        expect(homeCounts(null)).toEqual({ agents: 0, knowledge: 0, channels: 0 });
    });
});

describe("homeReadiness", () => {
    it("marks every step when the company is configured", () => {
        const readiness = homeReadiness(data());
        expect(readiness.done).toEqual({
            company: true,
            assistant: true,
            channel: true,
            test: true,
        });
        expect(readiness.pending).toEqual([]);
        expect(readiness.activeAgents).toBe(1);
    });

    it("keeps the pending steps in order", () => {
        const readiness = homeReadiness(
            data({
                agents: [],
                groups: [],
                integrations: {},
                tests: {},
            }),
        );
        expect(readiness.pending).toEqual(["assistant", "channel", "test"]);
    });

    it("does not count a disconnected channel or an empty test", () => {
        const readiness = homeReadiness(
            data({
                integrations: {
                    [agent.id]: [integration({ connection_state: "disconnected" })],
                },
                tests: {
                    [agent.id]: [{ ...conversation, message_count: 0, last_message_at: null }],
                },
            }),
        );
        expect(readiness.channelConnected).toBe(false);
        expect(readiness.testDone).toBe(false);
        expect(readiness.pending).toEqual(["channel", "test"]);
    });
});

describe("homeActivities", () => {
    it("sorts the newest first and limits the list", () => {
        const activities = homeActivities(
            data({
                groups: [
                    { ...group, updated_at: NOW - 3000 },
                    { ...group, id: "group-2", updated_at: NOW - 3100 },
                    { ...group, id: "group-3", updated_at: NOW - 3200 },
                ],
                products: [],
                tests: {},
                integrations: {
                    [agent.id]: [
                        integration({ configuracao: { phone: "(11) 99999-8888" } }),
                    ],
                },
            }),
        );
        expect(activities).toHaveLength(3);
        expect(activities.map((item) => item.kind)).toEqual([
            "channel",
            "knowledge",
            "knowledge",
        ]);
        expect(activities[0]?.subject).toBe("(11) 99999-8888");
    });

    it("ignores channels that are not a connected WhatsApp", () => {
        const activities = homeActivities(
            data({
                groups: [],
                products: [],
                tests: {},
                integrations: {
                    [agent.id]: [
                        integration({
                            kind: "site",
                            connection_state: "connected",
                            configuracao: {},
                        }),
                    ],
                },
            }),
        );
        expect(activities.some((item) => item.kind === "channel")).toBe(false);
    });
});

describe("integrationPhone", () => {
    it("reads the phone from the integration configuration", () => {
        expect(integrationPhone(integration({ configuracao: { phone: "123" } }))).toBe("123");
        expect(integrationPhone(integration({ configuracao: { telefone: "456" } }))).toBe("456");
        expect(integrationPhone(integration({ configuracao: {} }))).toBeUndefined();
    });
});
