import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, renderHook, waitFor } from "@testing-library/react";
import { setToken } from "../../api/client";
import { FakeServer } from "../../testing/server";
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
    homeData,
    homeReadiness,
    integrationPhone,
    invalidateHomeData,
    patchHomeAgentAvatar,
    useHomeData,
    whatsappIntegration,
    type HomeData,
} from "./homeData";
import { setLocale } from "../../i18n";
import { home as ptBRHome } from "../../i18n/pt-BR/home";

const avatarCache = vi.hoisted(() => ({ invalidate: vi.fn() }));

vi.mock("../../api/agentAvatars", async (importOriginal) => {
    const actual = await importOriginal<typeof import("../../api/agentAvatars")>();
    return {
        ...actual,
        invalidateAgentAvatar: (orgId: string, agentId: string) => {
            avatarCache.invalidate(orgId, agentId);
            actual.invalidateAgentAvatar(orgId, agentId);
        },
    };
});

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
    answered_turns: 2,
    last_turn_state: "done",
    created_at: NOW - 1000,
    updated_at: NOW - 900,
    last_message_at: NOW - 900,
} as TestConversation;

function integration(overrides: Partial<Integration>): Integration {
    return {
        id: "integration-1",
        agent_id: agent.id,
        kind: "whatsapp",
        status: "active",
        connection_state: "connected",
        version: 1,
        "has_secret": false,
        ...overrides,
    } as Integration;
}

const capabilities = {
    llm: { configured: true, default_model: "gemini" },
    search: { ready: true },
    handoff: { native_tool: true },
    contacts: { available: true },    active_contact: { available: true },
};

function data(overrides: Partial<HomeData> = {}): HomeData {
    return {
        org,
        agents: [agent],
        groups: [group],
        products: [product],
        integrations: [integration({})],
        tests: { [agent.id]: [conversation] },
        instructions: { [agent.id]: null },
        conversations: [],
        departments: [],
        capabilities,
        latestRealTurnState: null,
        ...overrides,
    };
}

describe("homeCounts", () => {
    it("counts agents, groups and only connected channels", () => {
        const value = data({
            integrations: [
                integration({ id: "a" }),
                integration({ id: "b", kind: "site", connection_state: "disconnected" }),
                integration({ id: "c", agent_id: null }),
            ],
        });
        expect(homeCounts(value)).toEqual({ agents: 1, knowledge: 1, channels: 2 });
    });

    it("counts a connected assistant-less WhatsApp channel", () => {
        const value = data({
            integrations: [
                integration({ id: "a", agent_id: null }),
                integration({ id: "b", agent_id: null, connection_state: "disconnected" }),
            ],
        });
        expect(homeCounts(value)).toEqual({ agents: 1, knowledge: 1, channels: 1 });
    });

    it("counts a connected member-owned WhatsApp channel", () => {
        const value = data({
            integrations: [
                integration({
                    id: "a",
                    agent_id: null,
                    owner_kind: "member",
                    owner_actor_id: "user:alice",
                }),
                integration({
                    id: "b",
                    agent_id: null,
                    owner_kind: "member",
                    owner_actor_id: "user:alice",
                    connection_state: "disconnected",
                }),
            ],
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
            knowledge: true,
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
                integrations: [],
                tests: {},
            }),
        );
        expect(readiness.pending).toEqual(["assistant", "knowledge", "channel", "test"]);
    });

    it("does not count a disconnected channel or an empty test", () => {
        const readiness = homeReadiness(
            data({
                integrations: [integration({ connection_state: "disconnected" })],
                tests: {
                    [agent.id]: [
                        {
                            ...conversation,
                            message_count: 0,
                            answered_turns: 0,
                            last_turn_state: null,
                            last_message_at: null,
                        },
                    ],
                },
            }),
        );
        expect(readiness.channelConnected).toBe(false);
        expect(readiness.testDone).toBe(false);
        expect(readiness.pending).toEqual(["channel", "test"]);
    });

    it("does not count a test with messages but no answered turn", () => {
        const readiness = homeReadiness(
            data({
                tests: {
                    [agent.id]: [
                        { ...conversation, answered_turns: 0, last_turn_state: "failed" },
                    ],
                },
            }),
        );
        expect(readiness.testDone).toBe(false);
        expect(readiness.done.test).toBe(false);
        expect(readiness.latestTestFailed).toBe(true);
        expect(readiness.pending).toEqual(["test"]);
    });

    it("marks the latest test failed only when the newest turn state failed", () => {
        const olderFailed = {
            ...conversation,
            id: "test-old",
            answered_turns: 1,
            last_turn_state: "failed",
            last_message_at: NOW - 2000,
            updated_at: NOW - 2000,
        };
        const newerDone = {
            ...conversation,
            id: "test-new",
            answered_turns: 1,
            last_turn_state: "done",
            last_message_at: NOW - 1000,
            updated_at: NOW - 1000,
        };
        const recovered = homeReadiness(
            data({ tests: { [agent.id]: [olderFailed, newerDone] } }),
        );
        expect(recovered.latestTestFailed).toBe(false);
        expect(recovered.testDone).toBe(true);

        const relapsed = homeReadiness(
            data({
                tests: {
                    [agent.id]: [
                        { ...newerDone, last_turn_state: "done", last_message_at: NOW - 2000 },
                        { ...olderFailed, last_turn_state: "failed", last_message_at: NOW - 1000, updated_at: NOW - 1000 },
                    ],
                },
            }),
        );
        expect(relapsed.latestTestFailed).toBe(true);
        expect(relapsed.testDone).toBe(true);
    });

    it("requires the configured capability and an answered turn for the AI fact", () => {
        const unconfigured = homeReadiness(
            data({
                capabilities: { ...capabilities, llm: { configured: false, default_model: "" } },
            }),
        );
        expect(unconfigured.aiConfigured).toBe(false);
        expect(unconfigured.aiConnected).toBe(false);

        const withoutProof = homeReadiness(
            data({
                tests: { [agent.id]: [{ ...conversation, answered_turns: 0, last_turn_state: null }] },
            }),
        );
        expect(withoutProof.aiConfigured).toBe(true);
        expect(withoutProof.aiConnected).toBe(false);

        const proven = homeReadiness(data());
        expect(proven.aiConnected).toBe(true);
    });

    it("treats a done latest real turn as proof without an answered test", () => {
        const readiness = homeReadiness(
            data({
                tests: { [agent.id]: [{ ...conversation, answered_turns: 0, last_turn_state: null }] },
                latestRealTurnState: "done",
            }),
        );
        expect(readiness.testDone).toBe(false);
        expect(readiness.aiConnected).toBe(true);
    });

    it("does not connect the AI from agent provider and model alone", () => {
        const readiness = homeReadiness(data({ capabilities: null }));
        expect(readiness.aiConfigured).toBe(false);
        expect(readiness.aiConnected).toBe(false);
    });

    it("marks knowledge done only when a group exists", () => {
        expect(homeReadiness(data({ groups: [] })).done.knowledge).toBe(false);
        expect(homeReadiness(data({ groups: [] })).pending).toContain("knowledge");
        expect(homeReadiness(data()).done.knowledge).toBe(true);
    });

    it("marks the channel step done for an assistant-less connected WhatsApp", () => {
        const readiness = homeReadiness(
            data({
                integrations: [
                    integration({
                        agent_id: null,
                        connection_state: "connected",
                        configuration: { phone: "5521973900086", department_id: "dept_1" },
                    }),
                ],
            }),
        );
        expect(readiness.channelConnected).toBe(true);
        expect(readiness.done.channel).toBe(true);
        expect(readiness.pending).not.toContain("channel");
    });

    it("marks the channel step done for a member-owned connected WhatsApp", () => {
        const readiness = homeReadiness(
            data({
                integrations: [
                    integration({
                        agent_id: null,
                        owner_kind: "member",
                        owner_actor_id: "user:alice",
                        connection_state: "connected",
                        configuration: { phone: "5521973900086" },
                    }),
                ],
            }),
        );
        expect(readiness.channelConnected).toBe(true);
        expect(readiness.done.channel).toBe(true);
        expect(readiness.pending).not.toContain("channel");
    });
});

describe("whatsappIntegration", () => {
    it("finds the first WhatsApp integration among the organization integrations", () => {
        const bound = integration({ id: "bound", agent_id: agent.id });
        expect(
            whatsappIntegration(
                data({
                    integrations: [
                        integration({ id: "site", kind: "site" }),
                        bound,
                    ],
                }),
            ),
        ).toBe(bound);
        const less = integration({ id: "less", agent_id: null });
        expect(whatsappIntegration(data({ integrations: [less] }))).toBe(less);
        expect(whatsappIntegration(data({ integrations: [] }))).toBeNull();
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
                integrations: [
                    integration({ configuration: { phone: "(11) 99999-8888" } }),
                ],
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
                integrations: [
                    integration({
                        kind: "site",
                        connection_state: "connected",
                        configuration: {},
                    }),
                ],
            }),
        );
        expect(activities.some((item) => item.kind === "channel")).toBe(false);
    });

    it("shows the channel activity with the formatted number", () => {
        const activities = homeActivities(
            data({
                groups: [],
                products: [],
                tests: {},
                integrations: [
                    integration({ configuration: { phone: "5521973900086" } }),
                ],
            }),
        );
        const channel = activities.find((item) => item.kind === "channel");
        expect(channel?.subject).toBe("+55 (21) 97390-0086");
    });

    it("records a member-owned channel with the resolved member name and actor id", () => {
        const base = data({
            groups: [],
            products: [],
            tests: {},
            conversations: [],
            integrations: [
                integration({
                    id: "int_member",
                    agent_id: null,
                    owner_kind: "member",
                    owner_actor_id: "user:alice",
                    connection_state: "connected",
                    configuration: { phone: "5521973900086" },
                }),
            ],
        });
        const named = homeActivities(
            base,
            undefined,
            (actorId) => (actorId === "user:alice" ? "Alice Souza" : ""),
        ).find((item) => item.kind === "channel");
        expect(named?.agentId).toBeUndefined();
        expect(named?.agentName).toBe("Alice Souza");
        expect(named?.memberActorId).toBe("user:alice");
        expect(named?.subject).toBe("+55 (21) 97390-0086");

        const fallback = homeActivities(base).find((item) => item.kind === "channel");
        expect(fallback?.agentName).toBe("alice");
        expect(fallback?.memberActorId).toBe("user:alice");
    });

    it("records an assistant-less channel without agentId and with the localized label", () => {
        const base = data({
            groups: [],
            products: [],
            tests: {},
            conversations: [],
            integrations: [
                integration({
                    id: "int_less",
                    agent_id: null,
                    connection_state: "connected",
                    configuration: { phone: "5521973900086" },
                }),
            ],
        });
        try {
            setLocale("en-US");
            const english = homeActivities(base).find((item) => item.kind === "channel");
            expect(english?.agentId).toBeUndefined();
            expect(english?.agentName).toBe("No assistant");
            expect(english?.subject).toBe("+55 (21) 97390-0086");

            setLocale("pt-BR");
            const portuguese = homeActivities(base).find((item) => item.kind === "channel");
            expect(portuguese?.agentId).toBeUndefined();
            expect(portuguese?.agentName).toBe(ptBRHome.channelNoAssistant);
        } finally {
            setLocale("en-US");
        }
    });

    it("turns a transferred conversation into an activity with the department and the client", () => {
        const activities = homeActivities(
            data({
                groups: [],
                products: [],
                tests: {},
                integrations: [],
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
                integrations: [],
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

    it("formats the phone for display", () => {
        expect(
            integrationPhone(integration({ configuration: { phone: "5521973900086" } })),
        ).toBe("+55 (21) 97390-0086");
        expect(
            integrationPhone(integration({ configuration: { phone: "(11) 99999-8888" } })),
        ).toBe("(11) 99999-8888");
    });
});

const avatarAgent = {
    ...agent,
    avatar_version: "v1",
    avatar_border_color: "rose",
} as Agent;

const otherAgent = {
    ...agent,
    id: "agent-2",
    name: "Leo Attendant",
    slug: "leo-attendant",
    avatar_version: "w1",
    avatar_border_color: "blue",
} as Agent;

function agentAvatarFrame(id: number, agentId: string, version: unknown, color: unknown): string {
    return (
        `id: ${id}\nevent: agent.avatar\ndata: {"seq":${id},"org_id":"${org.id}",` +
        `"kind":"agent.avatar","payload":{"agent_id":"${agentId}",` +
        `"avatar_version":${JSON.stringify(version)},"avatar_border_color":${JSON.stringify(color)}}}\n\n`
    );
}

function controllableStream() {
    const encoder = new TextEncoder();
    let controller: ReadableStreamDefaultController<Uint8Array> | null = null;
    let cancelled = false;
    const stream = new ReadableStream<Uint8Array>({
        start(next) {
            controller = next;
        },
        cancel() {
            cancelled = true;
        },
    });
    return {
        stream,
        push(frame: string) {
            act(() => {
                controller?.enqueue(encoder.encode(frame));
            });
        },
        wasCancelled: () => cancelled,
    };
}

function homeServer(stream: ReadableStream<Uint8Array>, agents: Agent[]): FakeServer {
    return new FakeServer()
        .respond("GET", "/events", { status: 200, stream })
        .respond("GET", "/agents?limit=", { status: 200, body: { items: agents } })
        .respond("GET", "/orgs/", (call) =>
            call.url.endsWith(`/orgs/${org.id}`)
                ? { status: 200, body: org }
                : {
                      status: 404,
                      body: { code: "not_found", message: "missing", details: null },
                  },
        )
        .install();
}

describe("homeData organization integrations", () => {
    beforeEach(() => {
        invalidateHomeData();
        setToken("poph_test_token");
    });

    afterEach(() => {
        vi.unstubAllGlobals();
        setToken(null);
        invalidateHomeData();
    });

    it("loads the organization integrations with one call and no per-assistant fan-out", async () => {
        const bound = integration({
            id: "int_bound",
            agent_id: agent.id,
            configuration: { phone: "5521973900086" },
        });
        const less = integration({
            id: "int_less",
            agent_id: null,
            configuration: { phone: "+5511999999999" },
        });
        const server = new FakeServer()
            .respond("GET", `/agents?limit=`, {
                status: 200,
                body: { items: [agent], next_cursor: null },
            })
            .respond("GET", `/integrations?limit=`, (call) =>
                call.url.endsWith(`/orgs/${org.id}/integrations?limit=200`)
                    ? { status: 200, body: { items: [bound, less], next_cursor: null } }
                    : {
                          status: 404,
                          body: { code: "not_found", message: "missing", details: null },
                      },
            )
            .respond("GET", "/orgs/", (call) =>
                call.url.endsWith(`/orgs/${org.id}`)
                    ? { status: 200, body: org }
                    : {
                          status: 404,
                          body: { code: "not_found", message: "missing", details: null },
                      },
            )
            .install();

        const loaded = await homeData(org.id);

        expect(loaded.integrations.map((item) => item.id)).toEqual([
            "int_bound",
            "int_less",
        ]);
        expect(loaded.integrations[0]?.agent_id).toBe(agent.id);
        expect(loaded.integrations[1]?.agent_id).toBeNull();
        expect(
            server.callsFor("GET", `/admin/v1/orgs/${org.id}/integrations`),
        ).toHaveLength(1);
        expect(
            server.calls.filter(
                (call) =>
                    call.method === "GET" &&
                    call.url.includes(`/agents/${agent.id}/integrations`),
            ),
        ).toHaveLength(0);
        expect(homeCounts(loaded).channels).toBe(2);
        expect(homeReadiness(loaded).channelConnected).toBe(true);
        expect(
            homeActivities(loaded).find((item) => item.kind === "channel")?.agentName,
        ).toBe(agent.name);
    });
});

describe("patchHomeAgentAvatar", () => {
    beforeEach(() => {
        invalidateHomeData();
        avatarCache.invalidate.mockClear();
        setToken("poph_test_token");
    });

    afterEach(() => {
        vi.unstubAllGlobals();
        setToken(null);
        invalidateHomeData();
    });

    it("patches the cached agent avatar and keeps the other agents untouched", async () => {
        const feed = controllableStream();
        homeServer(feed.stream, [avatarAgent, otherAgent]);
        const loaded = await homeData(org.id);
        const untouched = loaded.agents[1];

        expect(patchHomeAgentAvatar(org.id, agent.id, "v2", "teal")).toBe(true);

        const patched = await homeData(org.id);
        expect(patched).not.toBe(loaded);
        expect(patched.agents[0]?.avatar_version).toBe("v2");
        expect(patched.agents[0]?.avatar_border_color).toBe("teal");
        expect(patched.agents[1]).toBe(untouched);
    });

    it("is a no-op for an unknown agent, an unchanged avatar and a missing cache entry", async () => {
        const feed = controllableStream();
        homeServer(feed.stream, [avatarAgent]);
        const loaded = await homeData(org.id);

        expect(patchHomeAgentAvatar(org.id, "agent-missing", "v9", "teal")).toBe(false);
        expect(patchHomeAgentAvatar(org.id, agent.id, "v1", "rose")).toBe(false);
        expect(await homeData(org.id)).toBe(loaded);

        invalidateHomeData(org.id);
        expect(patchHomeAgentAvatar(org.id, agent.id, "v2", "teal")).toBe(false);
    });
});

describe("useHomeData agent.avatar", () => {
    beforeEach(() => {
        invalidateHomeData();
        avatarCache.invalidate.mockClear();
        setToken("poph_test_token");
    });

    afterEach(() => {
        vi.unstubAllGlobals();
        setToken(null);
        invalidateHomeData();
    });

    it("patches the rendered agent avatar live without a reload", async () => {
        const feed = controllableStream();
        const server = homeServer(feed.stream, [avatarAgent]);
        const { result } = renderHook(() => useHomeData(org.id));

        await waitFor(() => {
            expect(result.current.data?.agents[0]?.avatar_version).toBe("v1");
            expect(result.current.data?.agents[0]?.avatar_border_color).toBe("rose");
        });
        const before = result.current.data;

        feed.push(agentAvatarFrame(21, agent.id, "v2", "teal"));

        await waitFor(() => {
            expect(result.current.data?.agents[0]?.avatar_version).toBe("v2");
            expect(result.current.data?.agents[0]?.avatar_border_color).toBe("teal");
        });
        expect(result.current.data).not.toBe(before);
        expect(avatarCache.invalidate).toHaveBeenCalledWith(org.id, agent.id);
        expect(server.callsFor("GET", "/events")).toHaveLength(1);
    });

    it("clears the photo and the ring when the event removes the avatar", async () => {
        const feed = controllableStream();
        homeServer(feed.stream, [avatarAgent]);
        const { result } = renderHook(() => useHomeData(org.id));

        await waitFor(() => {
            expect(result.current.data?.agents[0]?.avatar_version).toBe("v1");
        });

        feed.push(agentAvatarFrame(22, agent.id, null, null));

        await waitFor(() => {
            expect(result.current.data?.agents[0]?.avatar_version).toBeNull();
            expect(result.current.data?.agents[0]?.avatar_border_color).toBeNull();
        });
    });

    it("ignores malformed payloads and unknown agents while still applying the next valid event", async () => {
        const feed = controllableStream();
        homeServer(feed.stream, [avatarAgent]);
        const { result } = renderHook(() => useHomeData(org.id));

        await waitFor(() => {
            expect(result.current.data?.agents[0]?.avatar_version).toBe("v1");
        });

        feed.push(agentAvatarFrame(23, agent.id, 4, "teal"));
        feed.push(agentAvatarFrame(24, "agent-missing", "v9", "teal"));
        feed.push(agentAvatarFrame(25, agent.id, "v2", "teal"));

        await waitFor(() => {
            expect(result.current.data?.agents[0]?.avatar_version).toBe("v2");
            expect(result.current.data?.agents[0]?.avatar_border_color).toBe("teal");
        });
        expect(avatarCache.invalidate.mock.calls).toEqual([
            [org.id, "agent-missing"],
            [org.id, agent.id],
        ]);
    });

    it("cancels the events subscription on unmount", async () => {
        const feed = controllableStream();
        homeServer(feed.stream, [avatarAgent]);
        const { result, unmount } = renderHook(() => useHomeData(org.id));

        await waitFor(() => {
            expect(result.current.data?.agents[0]?.avatar_version).toBe("v1");
        });

        unmount();

        await waitFor(() => {
            expect(feed.wasCancelled()).toBe(true);
        });
    });
});

describe("homeData with several WhatsApp numbers", () => {
    it("does not count an unfinished connection as connected", () => {
        const pending = integration({
            id: "int_pending",
            agent_id: null,
            status: "active",
            connection_state: "connecting",
            configuration: {},
        });
        const value = data({
            groups: [],
            products: [],
            tests: {},
            instructions: {},
            conversations: [],
            integrations: [pending],
        });

        expect(homeCounts(value).channels).toBe(0);
        expect(homeReadiness(value).channelConnected).toBe(false);
        expect(homeReadiness(value).done.channel).toBe(false);
        expect(homeActivities(value).filter((item) => item.kind === "channel")).toHaveLength(0);
    });

    it("lists one channel activity per number without duplicating the assistant", () => {
        const value = data({
            groups: [],
            products: [],
            tests: {},
            instructions: {},
            conversations: [],
            integrations: [
                integration({
                    id: "int_a",
                    agent_id: agent.id,
                    configuration: { phone: "5521973900086" },
                }),
                integration({
                    id: "int_b",
                    agent_id: agent.id,
                    configuration: { phone: "+5511999999999" },
                }),
            ],
        });

        const activities = homeActivities(value);
        const channels = activities.filter((item) => item.kind === "channel");
        expect(channels.map((item) => item.id).sort()).toEqual([
            "channel-int_a",
            "channel-int_b",
        ]);
        expect(channels.map((item) => item.subject).sort()).toEqual([
            "+55 (11) 99999-9999",
            "+55 (21) 97390-0086",
        ]);
        expect(new Set(channels.map((item) => item.agentId))).toEqual(new Set([agent.id]));
        expect(activities.filter((item) => item.kind === "agent")).toHaveLength(0);
        expect(homeCounts(value).channels).toBe(2);
    });
});
