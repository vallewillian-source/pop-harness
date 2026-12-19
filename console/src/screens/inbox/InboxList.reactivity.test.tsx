import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { clearAgentAvatarCache } from "../../api/agentAvatars";
import { clearAvatarCache } from "../../api/avatars";
import { setToken } from "../../api/client";
import type { InboxConversation } from "../../api/inbox";
import { clearPeopleCache } from "../../hooks/usePeople";
import { FakeServer } from "../../testing/server";
import { InboxList } from "./InboxList";

const observed = vi.hoisted(() => ({
    items: [] as InboxConversation[],
}));

vi.mock("../../session/Session", () => ({
    useSession: () => ({
        session: {
            token: "poph_test",
            scope: "org",
            orgs: [{ id: "org_1", name: "Aurora Clinic", slug: "aurora", status: "active" }],
            kind: "human",
            role: "operator",
            level: "write",
            user: {
                id: "actor_1",
                email: "marina@example.com",
                display_name: "Marina Souza",
                organizations: [],
            },
        },
        canWrite: true,
        canAdmin: false,
    }),
}));

vi.mock("../../components/inbox/inboxData", async (importOriginal) => {
    const actual = await importOriginal<typeof import("../../components/inbox/inboxData")>();
    return {
        ...actual,
        useInboxConversations: (
            orgId: string,
            filters: Parameters<typeof actual.useInboxConversations>[1],
        ) => {
            const result = actual.useInboxConversations(orgId, filters);
            observed.items = result.items;
            return result;
        },
    };
});

const ORG = "org_1";
const NOW = Date.UTC(2026, 11, 18, 15, 0, 0);

const DEPARTMENTS = {
    items: [
        {
            id: "dep_1",
            org_id: ORG,
            name: "Reception",
            description: "",
            status: "active",
            created_at: 1,
            updated_at: 1,
            version: 1,
        },
    ],
    next_cursor: null,
};

function conversation(overrides: Record<string, unknown> = {}): InboxConversation {
    return {
        id: "conv_1",
        org_id: ORG,
        agent_id: "agt_1",
        channel: "whatsapp",
        status: "open",
        external_peer: "5511999990000",
        client_name: "Ana Paula",
        agent_name: "Bia",
        agent: { id: "agt_1", name: "Bia" },
        summary: null,
        target_department_id: "dep_1",
        assignee_id: null,
        version: 1,
        created_at: NOW - 3_600_000,
        updated_at: NOW - 60_000,
        last_message_at: NOW - 60_000,
        last_message: {
            text: "Hello",
            at: NOW - 60_000,
            origin: "client",
            author_name: null,
        },
        unread: 0,
        ...overrides,
    } as InboxConversation;
}

type StreamControl = {
    push: (frame: string) => void;
};

function streamServer(items: InboxConversation[]): { server: FakeServer; control: StreamControl } {
    let controller: ReadableStreamDefaultController<Uint8Array> | null = null;
    const stream = new ReadableStream<Uint8Array>({
        start(inner) {
            controller = inner;
        },
    });
    const server = new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/conversations`, {
            status: 200,
            body: {
                items,
                counts: {
                    all: items.length,
                    queue: items.filter((item) => item.owner_type === "queue").length,
                    mine: 0,
                    ai: items.length,
                    unread: 0,
                    closed: 0,
                },
                next_cursor: null,
            },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/departments`, { status: 200, body: DEPARTMENTS })
        .respond("GET", `/admin/v1/orgs/${ORG}/integrations`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/events`, { status: 200, stream })
        .install();
    return {
        server,
        control: {
            push: (frame: string) => {
                controller?.enqueue(new TextEncoder().encode(frame));
            },
        },
    };
}

function build() {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/inbox`]}>
            <Routes>
                <Route path="/orgs/:orgId/inbox" element={<InboxList />} />
            </Routes>
        </MemoryRouter>,
    );
}

function row(conversationId: string): HTMLElement {
    const element = document.querySelector(
        `[data-conversation-id="${conversationId}"]`,
    ) as HTMLElement | null;
    if (element === null) throw new Error(`row ${conversationId} not rendered`);
    return element;
}

async function settle() {
    await act(async () => {
        await new Promise((resolve) => setTimeout(resolve, 25));
    });
}

beforeEach(() => {
    vi.stubGlobal("scrollTo", vi.fn());
    Element.prototype.scrollIntoView = vi.fn();
    clearAvatarCache();
    clearAgentAvatarCache();
    clearPeopleCache();
    observed.items = [];
    setToken("poph_test_token");
});

afterEach(() => {
    vi.useRealTimers();
    clearAvatarCache();
    clearAgentAvatarCache();
    clearPeopleCache();
    observed.items = [];
    setToken(null);
    vi.unstubAllGlobals();
});

describe("Inbox list reactivity", () => {
    it("patches the assistant avatar on rows owned by that assistant from agent.avatar", async () => {
        const first = conversation({
            id: "conv_ai_1",
            client_name: "Ana First",
            owner_type: "agent",
            agent_id: "agt_1",
            agent_name: "Bia",
            agent: { id: "agt_1", name: "Bia" },
            agent_avatar_version: "v1",
            agent_avatar_border_color: "blue",
        });
        const second = conversation({
            id: "conv_ai_2",
            client_name: "Carlos Second",
            owner_type: "agent",
            agent_id: "agt_2",
            agent_name: "Lia",
            agent: { id: "agt_2", name: "Lia" },
            agent_avatar_version: "v9",
            agent_avatar_border_color: "teal",
        });
        const { server, control } = streamServer([first, second]);
        build();

        expect(await screen.findByText("Ana First")).toBeInTheDocument();
        expect(screen.getByText("Carlos Second")).toBeInTheDocument();
        expect(observed.items.find((item) => item.id === "conv_ai_1")).toMatchObject({
            agent_avatar_version: "v1",
            agent_avatar_border_color: "blue",
        });

        act(() => {
            control.push(
                'id: 20\nevent: agent.avatar\ndata: {"seq":20,"org_id":"org_1","kind":"agent.avatar","payload":{"agent_id":"agt_1","avatar_version":"v2","avatar_border_color":"rose"}}\n\n',
            );
        });

        await waitFor(() => {
            expect(observed.items.find((item) => item.id === "conv_ai_1")).toMatchObject({
                agent_avatar_version: "v2",
                agent_avatar_border_color: "rose",
            });
        });
        expect(observed.items.find((item) => item.id === "conv_ai_2")).toMatchObject({
            agent_avatar_version: "v9",
            agent_avatar_border_color: "teal",
        });
        expect(within(row("conv_ai_1")).getByText("Ana First")).toBeInTheDocument();
        expect(within(row("conv_ai_2")).getByText("Carlos Second")).toBeInTheDocument();
        expect(server.callsFor("GET", `/admin/v1/orgs/${ORG}/conversations`)).toHaveLength(1);
    });

    it("clears the assistant avatar fields when agent.avatar removes the avatar", async () => {
        const item = conversation({
            id: "conv_ai_clear",
            client_name: "Ana Clear",
            owner_type: "agent",
            agent_id: "agt_1",
            agent_avatar_version: "v1",
            agent_avatar_border_color: "blue",
        });
        const { control } = streamServer([item]);
        build();

        expect(await screen.findByText("Ana Clear")).toBeInTheDocument();

        act(() => {
            control.push(
                'id: 21\nevent: agent.avatar\ndata: {"seq":21,"org_id":"org_1","kind":"agent.avatar","payload":{"agent_id":"agt_1","avatar_version":null,"avatar_border_color":null}}\n\n',
            );
        });

        await waitFor(() => {
            expect(observed.items.find((entry) => entry.id === "conv_ai_clear")).toMatchObject({
                agent_avatar_version: null,
                agent_avatar_border_color: null,
            });
        });
    });

    it("advances the waiting time label when the clock ticks with no events", async () => {
        vi.useFakeTimers({ toFake: ["setInterval", "clearInterval", "Date"] });
        vi.setSystemTime(NOW);
        const waiting = conversation({
            id: "conv_wait",
            client_name: "Ana Waiting",
            status: "transferred",
            owner_type: "queue",
            transferred_at: NOW - 5 * 60_000,
            last_message_at: NOW - 5 * 60_000,
            last_message: {
                text: "Waiting here",
                at: NOW - 5 * 60_000,
                origin: "client",
                author_name: null,
            },
        });
        streamServer([waiting]);
        build();

        expect(await screen.findByText("Ana Waiting")).toBeInTheDocument();
        expect(await screen.findByText("Live")).toBeInTheDocument();
        await settle();
        expect(within(row("conv_wait")).getByText("5 min")).toBeInTheDocument();

        await act(async () => {
            vi.advanceTimersByTime(180_000);
        });

        expect(within(row("conv_wait")).getByText("8 min")).toBeInTheDocument();
    });

    it("advances the relative time label when the clock ticks with no events", async () => {
        vi.useFakeTimers({ toFake: ["setInterval", "clearInterval", "Date"] });
        vi.setSystemTime(NOW);
        const recent = conversation({
            id: "conv_relative",
            client_name: "Ana Relative",
            owner_type: "agent",
            last_message_at: NOW - 60_000,
            last_message: {
                text: "Just arrived",
                at: NOW - 60_000,
                origin: "client",
                author_name: null,
            },
        });
        streamServer([recent]);
        build();

        expect(await screen.findByText("Ana Relative")).toBeInTheDocument();
        expect(await screen.findByText("Live")).toBeInTheDocument();
        await settle();
        expect(within(row("conv_relative")).getByText("1 min")).toBeInTheDocument();

        await act(async () => {
            vi.advanceTimersByTime(120_000);
        });

        expect(within(row("conv_relative")).getByText("3 min")).toBeInTheDocument();
    });

    it("clears the clock interval when unmounted", async () => {
        vi.useFakeTimers({ toFake: ["setInterval", "clearInterval", "Date"] });
        vi.setSystemTime(NOW);
        streamServer([conversation({ id: "conv_plain", client_name: "Ana Plain" })]);
        const view = build();

        expect(await screen.findByText("Ana Plain")).toBeInTheDocument();
        expect(vi.getTimerCount()).toBe(1);

        view.unmount();

        expect(vi.getTimerCount()).toBe(0);
        vi.advanceTimersByTime(60_000);
        expect(vi.getTimerCount()).toBe(0);
    });

    it("shows the row typing chip on turn.started and clears it on turn.finished", async () => {
        const item = conversation({
            id: "conv_typing",
            client_name: "Ana Typing",
            owner_type: "agent",
            agent_id: "agt_1",
            agent_name: "Bia",
            agent: { id: "agt_1", name: "Bia" },
        });
        const { control } = streamServer([item]);
        build();

        expect(await screen.findByText("Ana Typing")).toBeInTheDocument();
        expect(screen.queryByText("Bia is typing…")).toBeNull();

        const created = Date.now();
        act(() => {
            control.push(
                `id: 30\nevent: turn.started\ndata: {"seq":30,"org_id":"org_1","conversation_id":"conv_typing","kind":"turn.started","payload":{"conversation_id":"conv_typing","turn_id":"turn_1","state":"running"},"created_at":${created}}\n\n`,
            );
        });

        expect(await screen.findByText("Bia is typing…")).toBeInTheDocument();
        expect(within(row("conv_typing")).getByText("Bia is typing…")).toBeInTheDocument();

        act(() => {
            control.push(
                `id: 31\nevent: turn.finished\ndata: {"seq":31,"org_id":"org_1","conversation_id":"conv_typing","kind":"turn.finished","payload":{"conversation_id":"conv_typing","turn_id":"turn_1","state":"done"},"created_at":${created}}\n\n`,
            );
        });

        await waitFor(() => {
            expect(screen.queryByText("Bia is typing…")).toBeNull();
        });
    });

    it("drops the row typing chip when the turn start is older than the safety window", async () => {
        const item = conversation({
            id: "conv_stale",
            client_name: "Ana Stale",
            owner_type: "agent",
            agent_id: "agt_1",
            agent_name: "Bia",
            agent: { id: "agt_1", name: "Bia" },
        });
        const { control } = streamServer([item]);
        build();

        expect(await screen.findByText("Ana Stale")).toBeInTheDocument();
        const created = Date.now() - 10 * 60_000;
        act(() => {
            control.push(
                `id: 32\nevent: turn.started\ndata: {"seq":32,"org_id":"org_1","conversation_id":"conv_stale","kind":"turn.started","payload":{"conversation_id":"conv_stale","turn_id":"turn_stale","state":"running"},"created_at":${created}}\n\n`,
            );
        });
        await settle();
        expect(screen.queryByText("Bia is typing…")).toBeNull();
    });
});
