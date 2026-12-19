import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, renderHook } from "@testing-library/react";
import type { Agent } from "../../api/agents";
import type { Integration } from "../../api/integrations";
import type { Department } from "../../api/structure";
import type { Person } from "../../extensions/registry";
import type { HomeData } from "../shell/homeData";
import {
    channelOwner,
    integrationDepartment,
    isConnected,
    isSiteKind,
    isUnfinishedConnection,
    isWhatsappKind,
    ownerName,
    resolveChannelPerson,
    siteUrl,
    useChannelsData,
    whatsappInstance,
    whatsappPhone,
} from "./channelData";
import { siteHref, snippetFor } from "./EssentialChannels";

const state = vi.hoisted(() => ({ data: null as HomeData | null }));
const peopleState = vi.hoisted(() => ({ people: [] as Person[] }));

vi.mock("../../hooks/usePeople", () => ({
    usePeople: () => ({
        people: peopleState.people,
        loading: false,
        error: null,
        refresh: vi.fn(),
    }),
}));

vi.mock("../shell/homeData", async (importOriginal) => {
    const actual = await importOriginal<typeof import("../shell/homeData")>();
    return {
        ...actual,
        useHomeData: () => ({
            data: state.data,
            loading: false,
            error: null,
            updatedAt: null,
            reload: vi.fn(),
        }),
    };
});

const ORG = "org_channels_data";

const agent = {
    id: "agent_1",
    org_id: ORG,
    name: "Example assistant",
    slug: "example-assistant",
    description: "",
    status: "active",
    default_department_id: null,
    human_handoff_department_id: null,
    version: 1,
    created_at: 1,
    updated_at: 1,
} as Agent;

const department = {
    id: "dept_reception",
    org_id: ORG,
    name: "Reception",
    description: "",
    status: "active",
    version: 1,
    created_at: 1,
    updated_at: 1,
} as Department;

function integration(overrides: Partial<Integration> = {}): Integration {
    return {
        id: "int-1",
        agent_id: null,
        kind: "whatsapp",
        status: "active",
        connection_state: "disconnected",
        version: 1,
        has_secret: false,
        ["configuration"]: {},
        ...overrides,
    };
}

function homeData(overrides: Partial<HomeData> = {}): HomeData {
    return {
        org: {
            id: ORG,
            name: "Example company",
            slug: "example-company",
            status: "active",
            config: {},
            version: 1,
            created_at: 1,
            updated_at: 1,
        } as HomeData["org"],
        agents: [agent],
        groups: [],
        products: [],
        integrations: [],
        tests: {},
        instructions: {},
        conversations: [],
        departments: [department],
        capabilities: null,
        latestRealTurnState: null,
        ...overrides,
    };
}

describe("channelData", () => {
    it("classifies WhatsApp and site kinds without case sensitivity", () => {
        expect(isWhatsappKind("WhatsApp")).toBe(true);
        expect(isWhatsappKind("webchat")).toBe(false);
        expect(isSiteKind("web-chat")).toBe(true);
        expect(isSiteKind("SITE")).toBe(true);
        expect(isSiteKind("whatsapp")).toBe(false);
    });

    it("reads phone, instance and site URL from the integration configuration", () => {
        const channel = integration({
            ["configuration"]: {
                phone: "(11) 99999-8888",
                instance: "clinica_aurora_bia",
                public_url: "chat.auroraclinic.example",
            },
        });
        expect(whatsappPhone(channel)).toBe("(11) 99999-8888");
        expect(whatsappInstance(channel)).toBe("clinica_aurora_bia");
        expect(siteUrl(channel)).toBe("chat.auroraclinic.example");
    });

    it("prefers the first configured phone and ignores empty values", () => {
        const channel = integration({
            ["configuration"]: { phone: "", ["telefone"]: "(11) 98888-7777", ["numero"]: "11999998888" },
        });
        expect(whatsappPhone(channel)).toBe("(11) 98888-7777");
    });

    it("only treats connected as connected", () => {
        expect(isConnected(integration({ connection_state: "connected" }))).toBe(true);
        expect(isConnected(integration({ connection_state: "awaiting_scan" }))).toBe(false);
    });
});

describe("site embed", () => {
    it("normalizes the public URL before opening or embedding", () => {
        expect(siteHref("chat.auroraclinic.example")).toBe(
            "https://chat.auroraclinic.example",
        );
        expect(siteHref("https://chat.auroraclinic.example/")).toBe(
            "https://chat.auroraclinic.example/",
        );
    });

    it("builds the snippet without duplicating the protocol", () => {
        expect(snippetFor("https://chat.auroraclinic.example/", "bia-attendant")).toBe(
            '<script src="https://chat.auroraclinic.example/widget.js"\n  data-assistant="bia-attendant" async></script>',
        );
    });
});

describe("channelData owner union", () => {
    afterEach(() => {
        cleanup();
        state.data = null;
        peopleState.people = [];
    });

    it("derives agent, member and none owners from owner_kind and legacy fields", () => {
        peopleState.people = [{ actorId: "user:alice", name: "Alice Souza" }];
        state.data = homeData({
            integrations: [
                integration({
                    id: "int_agent",
                    agent_id: agent.id,
                    connection_state: "connected",
                }),
                integration({
                    id: "int_member",
                    agent_id: null,
                    owner_kind: "member",
                    owner_actor_id: "user:alice",
                    connection_state: "connected",
                }),
                integration({
                    id: "int_legacy_member",
                    agent_id: null,
                    owner_actor_id: "user:alice",
                    connection_state: "connected",
                }),
                integration({
                    id: "int_none",
                    agent_id: null,
                    configuration: { department_id: department.id },
                    connection_state: "connected",
                }),
            ],
        });

        const { result } = renderHook(() => useChannelsData(ORG));
        const byId = new Map(
            result.current.integrations.map((item) => [item.integration.id, item]),
        );

        expect(byId.get("int_agent")?.owner).toEqual({ kind: "agent", agent });
        expect(byId.get("int_member")?.owner).toEqual({
            kind: "member",
            person: { actorId: "user:alice", name: "Alice Souza" },
        });
        expect(byId.get("int_legacy_member")?.owner).toEqual({
            kind: "member",
            person: { actorId: "user:alice", name: "Alice Souza" },
        });
        expect(byId.get("int_none")?.owner).toEqual({
            kind: "none",
            department,
        });
        expect(result.current.whatsappChannels.find((item) => item.integration.id === "int_member")?.owner).toEqual({
            kind: "member",
            person: { actorId: "user:alice", name: "Alice Souza" },
        });
    });

    it("falls back to the actor id name when the member is missing from the people list", () => {
        peopleState.people = [];
        state.data = homeData({
            integrations: [
                integration({
                    id: "int_member",
                    agent_id: null,
                    owner_kind: "member",
                    owner_actor_id: "user:ghost",
                    connection_state: "connected",
                }),
            ],
        });

        const { result } = renderHook(() => useChannelsData(ORG));
        expect(result.current.whatsappChannels[0]?.owner).toEqual({
            kind: "member",
            person: { actorId: "user:ghost", name: "ghost" },
        });
    });

    it("keeps the owner union helpers aligned with the derivation", () => {
        expect(
            channelOwner(
                integration({
                    agent_id: null,
                    owner_kind: "member",
                    owner_actor_id: "user:alice",
                }),
                null,
                null,
                [{ actorId: "user:alice", name: " Alice Souza " }],
            ),
        ).toEqual({
            kind: "member",
            person: { actorId: "user:alice", name: "Alice Souza" },
        });
        expect(resolveChannelPerson("user:alice", [{ actorId: "user:alice", name: " " }])).toEqual({
            actorId: "user:alice",
            name: "alice",
        });
        expect(
            ownerName({ kind: "none", department: null }),
        ).toBeNull();
    });
});

describe("channelData organization integrations", () => {
    afterEach(() => {
        cleanup();
        state.data = null;
    });

    it("resolves the department from configuration.department_id", () => {
        expect(integrationDepartment(integration(), [department])).toBeNull();
        expect(
            integrationDepartment(
                integration({ configuration: { department_id: "missing" } }),
                [department],
            ),
        ).toBeNull();
        expect(
            integrationDepartment(
                integration({ configuration: { department_id: department.id } }),
                [department],
            ),
        ).toBe(department);
    });

    it("builds mixed assistant and assistant-less connections from the integrations list", () => {
        state.data = homeData({
            integrations: [
                integration({
                    id: "int_assisted",
                    agent_id: agent.id,
                    connection_state: "connected",
                    configuration: { phone: "5521973900086" },
                }),
                integration({
                    id: "int_less",
                    agent_id: null,
                    connection_state: "connected",
                    configuration: {
                        phone: "+5511999999999",
                        department_id: department.id,
                    },
                }),
                integration({
                    id: "int_site",
                    agent_id: null,
                    kind: "webchat",
                    connection_state: "connected",
                    configuration: {
                        public_url: "chat.example.test",
                        department_id: department.id,
                    },
                }),
            ],
        });

        const { result } = renderHook(() => useChannelsData(ORG));
        const data = result.current;

        expect(data.integrations.map((item) => item.integration.id)).toEqual([
            "int_assisted",
            "int_less",
            "int_site",
        ]);
        expect(data.whatsappChannels).toHaveLength(2);
        expect(data.whatsappChannels[0]).toMatchObject({
            agent,
            department: null,
            phone: "5521973900086",
            connected: true,
        });
        expect(data.whatsappChannels[1]?.agent).toBeNull();
        expect(data.whatsappChannels[1]?.department).toBe(department);
        expect(data.whatsappChannels[1]?.phone).toBe("+5511999999999");
        expect(data.whatsappChannels[1]?.connected).toBe(true);
        expect(data.sites).toHaveLength(1);
        expect(data.sites[0]?.agent).toBeNull();
        expect(data.sites[0]?.department).toBe(department);
        expect(data.sites[0]?.url).toBe("chat.example.test");
        expect(data.connectedCount).toBe(3);
    });

    it("lists an assistant-less channel even when the organization has no listed agents", () => {
        state.data = homeData({
            agents: [],
            integrations: [
                integration({
                    id: "int_less",
                    agent_id: null,
                    connection_state: "connected",
                    configuration: {
                        phone: "5521973900086",
                        department_id: department.id,
                    },
                }),
            ],
        });

        const { result } = renderHook(() => useChannelsData(ORG));

        expect(result.current.whatsappChannels).toHaveLength(1);
        expect(result.current.whatsappChannels[0]?.agent).toBeNull();
        expect(result.current.whatsappChannels[0]?.department?.name).toBe("Reception");
        expect(result.current.connectedCount).toBe(1);
    });
});

describe("channelData unfinished connections", () => {
    afterEach(() => {
        cleanup();
        state.data = null;
    });

    it("flags a WhatsApp integration without phone, not connected and without conversations", () => {
        state.data = homeData({
            integrations: [
                integration({
                    id: "int_pending",
                    agent_id: null,
                    connection_state: "connecting",
                    configuration: {},
                }),
            ],
        });

        const { result } = renderHook(() => useChannelsData(ORG));
        expect(result.current.whatsappChannels[0]?.unfinished).toBe(true);
        expect(result.current.connectedCount).toBe(0);
    });

    it("does not flag a connection that already has a conversation", () => {
        state.data = homeData({
            integrations: [
                integration({
                    id: "int_pending",
                    agent_id: null,
                    connection_state: "disconnected",
                    configuration: {},
                }),
            ],
            conversations: [
                {
                    id: "conv_1",
                    org_id: ORG,
                    integration_id: "int_pending",
                    agent_id: null,
                    channel: "whatsapp",
                    status: "transferred",
                    external_peer: "5511999999999",
                    summary: null,
                    target_department_id: null,
                    assignee_id: null,
                    version: 1,
                    created_at: 1,
                    updated_at: 1,
                    last_message_at: 1,
                } as HomeData["conversations"][number],
            ],
        });

        const { result } = renderHook(() => useChannelsData(ORG));
        expect(result.current.whatsappChannels[0]?.unfinished).toBe(false);
    });

    it("treats a phone-bearing or connected integration as finished", () => {
        expect(isUnfinishedConnection("", "connecting", "int_1")).toBe(true);
        expect(isUnfinishedConnection("5521973900086", "disconnected", "int_1")).toBe(false);
        expect(isUnfinishedConnection("", "connected", "int_1")).toBe(false);
    });
});
