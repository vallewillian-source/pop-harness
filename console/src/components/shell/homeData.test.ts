import { describe, expect, it } from "vitest";
import type { Agent } from "../../api/agents";
import type { Integration } from "../../api/integrations";
import type { KnowledgeGroup } from "../../api/knowledge";
import type { Product } from "../../api/products";
import type { TestConversation } from "../../api/testChat";
import type { InboxConversation } from "../../api/inbox";
import type { Department } from "../../api/structure";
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
    name: "Aurora Clinic",
    slug: "aurora-clinic",
    status: "active",
    config: {},
    version: 1,
    created_at: NOW - 5000,
    updated_at: NOW - 4000,
} as Org;

const agent = {
    id: "agent-1",
    org_id: org.id,
    name: "Bia Attendant",
    slug: "bia-attendant",
    description: "Answers questions and books appointments",
    status: "active",
    provider: "antigravity2api",
    model: "gemini",
    default_department_id: null,
    human_handoff_department_id: null,
    version: 1,
    created_at: NOW - 3000,
    updated_at: NOW - 2000,
} as Agent;

const group = {
    id: "group-1",
    org_id: org.id,
    name: "Policies and hours",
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

function integration(overrides: Partial<Integration>): Integration {
    return {
        id: "integration-1",
        kind: "whatsapp",
        status: "active",
        connection_state: "connected",
        version: 1,
        "has_secret": false,
        ...overrides,
    } as Integration;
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
        conversations: [],
        departments: [],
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
                        integration({ configuration: { phone: "(11) 99999-8888" } }),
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
                            configuration: {},
                        }),
                    ],
                },
            }),
        );
        expect(activities.some((item) => item.kind === "channel")).toBe(false);
    });

    it("turns a transferred conversation into an activity with the department and the client", () => {
        const activities = homeActivities(
            data({
                groups: [],
                products: [],
                tests: {},
                integrations: {},
                conversations: [
                    {
                        id: "conversation-9",
                        org_id: org.id,
                        agent_id: agent.id,
                        channel: "whatsapp",
                        status: "transferred",
                        external_peer: "5511999998888",
                        client_name: "Ana Paula",
                        agent_name: "Bia Attendant",
                        summary: null,
                        target_department_id: "department-9",
                        assignee_id: null,
                        version: 1,
                        created_at: NOW - 500,
                        updated_at: NOW - 100,
                        last_message_at: NOW - 200,
                        transferred_at: NOW - 150,
                    } as InboxConversation,
                ],
                departments: [
                    {
                        id: "department-9",
                        org_id: org.id,
                        name: "Reception",
                        description: "",
                        status: "active",
                        version: 1,
                        created_at: NOW,
                        updated_at: NOW,
                    } as Department,
                ],
            }),
        );

        const conversationActivity = activities.find((item) => item.kind === "conversation");
        expect(conversationActivity?.id).toBe("conversation-conversation-9");
        expect(conversationActivity?.conversationId).toBe("conversation-9");
        expect(conversationActivity?.departmentName).toBe("Reception");
        expect(conversationActivity?.clientName).toBe("Ana Paula");
        expect(conversationActivity?.agentName).toBe("Bia Attendant");
        expect(conversationActivity?.at).toBe(NOW - 150);
        expect(conversationActivity?.clientName).not.toBe("5511999998888");
    });

    it("keeps the conversation activity without a client, agent or department name", () => {
        const activities = homeActivities(
            data({
                groups: [],
                products: [],
                tests: {},
                integrations: {},
                conversations: [
                    {
                        id: "conversation-10",
                        org_id: org.id,
                        agent_id: agent.id,
                        channel: "whatsapp",
                        status: "transferred",
                        external_peer: "5511999997777",
                        client_name: null,
                        agent_name: null,
                        summary: null,
                        target_department_id: null,
                        assignee_id: null,
                        version: 1,
                        created_at: NOW - 500,
                        updated_at: NOW - 400,
                        last_message_at: null,
                        transferred_at: null,
                    } as InboxConversation,
                ],
            }),
        );

        const conversationActivity = activities.find((item) => item.kind === "conversation");
        expect(conversationActivity?.clientName).toBeUndefined();
        expect(conversationActivity?.agentName).toBeUndefined();
        expect(conversationActivity?.departmentName).toBeUndefined();
        expect(conversationActivity?.at).toBe(NOW - 400);
    });
});

describe("integrationPhone", () => {
    it("reads the phone from the integration configuration", () => {
        expect(integrationPhone(integration({ configuration: { phone: "123" } }))).toBe("123");
        expect(integrationPhone(integration({ configuration: {} }))).toBeUndefined();
    });
});
