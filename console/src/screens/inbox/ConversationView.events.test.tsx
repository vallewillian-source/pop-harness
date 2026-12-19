import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { clearAvatarCache } from "../../api/avatars";
import { setToken } from "../../api/client";
import { clearAttachmentSources } from "../../hooks/useAttachmentSource";
import { clearPeopleCache } from "../../hooks/usePeople";
import { ConversationView } from "./ConversationView";
import { FakeServer, apiError } from "../../testing/server";

type FakeSession = {
    token: string;
    scope: string;
    orgs: Array<{ id: string; name: string; slug: string; status: string }>;
    kind: string;
    role: string | null;
    level: string;
    user: { id: string; email: string; display_name: string; organizations: unknown[] } | null;
};

let currentSession: FakeSession | null = null;
let currentCanWrite = true;

vi.mock("../../session/Session", () => ({
    useSession: () => ({
        session: currentSession,
        canWrite: currentCanWrite,
        canAdmin: currentCanWrite,
    }),
}));

const ORG = "org_1";
const CONVERSATION = "conv_1";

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
};

const MEMBERS = {
    items: [{ department_id: "dep_1", actor_ids: ["actor_1", "user_2"] }],
    next_cursor: null,
};

function conversation(overrides: Record<string, unknown> = {}) {
    return {
        id: CONVERSATION,
        org_id: ORG,
        agent_id: "agent_1",
        channel: "whatsapp",
        status: "transferred",
        external_peer: "5511999990000",
        client_name: "Ana Paula",
        agent_name: "Bia",
        summary: "Check-up values",
        target_department_id: "dep_1",
        assignee_id: "actor_1",
        version: 3,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_300_000,
        last_message_at: 1_700_000_300_000,
        unread: 0,
        last_read_message_id: null,
        ...overrides,
    };
}

function message(overrides: Record<string, unknown> = {}) {
    return {
        id: "msg_1",
        org_id: ORG,
        conversation_id: CONVERSATION,
        direction: "in",
        role: "user",
        origin: "human",
        author_id: null,
        author_name: null,
        text: "What does the check-up cost?",
        attachments: null,
        turn_id: null,
        created_at: 1_700_000_060_000,
        ...overrides,
    };
}

let streamController: ReadableStreamDefaultController<Uint8Array> | null = null;
let detailMode: { status: number; body: Record<string, unknown> };

type EventsResponse = {
    status: number;
    stream?: ReadableStream<Uint8Array>;
    body?: unknown;
};

type InstallOptions = {
    eventsStatus?: number;
    turns?: Array<Record<string, unknown>>;
    events?: () => EventsResponse;
};

function install(options: InstallOptions = {}) {
    const stream = new ReadableStream<Uint8Array>({
        start(controller) {
            streamController = controller;
        },
    });
    const server = new FakeServer();
    server
        .respond("GET", `/conversations/${CONVERSATION}/turns`, {
            status: 200,
            body: { items: options.turns ?? [], next_cursor: null },
        })
        .respond("GET", `/conversations/${CONVERSATION}/messages`, {
            status: 200,
            body: { items: [message()], next_cursor: null },
        })
        .respond("POST", `/conversations/${CONVERSATION}/read`, {
            status: 200,
            body: {
                conversation_id: CONVERSATION,
                actor_id: "actor_1",
                last_read_message_id: null,
                updated_at: 1,
            },
        })
        .respond("GET", "/departments", { status: 200, body: DEPARTMENTS })
        .respond("GET", "/members", { status: 200, body: MEMBERS })
        .respond("GET", "/assistant/threads?limit=50", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", "/events", () => {
            if (options.events) return options.events();
            return {
                status: options.eventsStatus ?? 200,
                body: options.eventsStatus === undefined ? undefined : {},
                stream: options.eventsStatus === undefined ? stream : undefined,
            };
        })
        .respond("GET", `/conversations/${CONVERSATION}/avatar`, {
            status: 404,
            body: { code: "avatar_unavailable", message: "no avatar" },
        })
        .respond("GET", `/conversations/${CONVERSATION}`, () => {
            if (detailMode.status !== 200) {
                return apiError(detailMode.status, "error", "conversation unavailable");
            }
            return { status: 200, body: detailMode.body };
        })
        .install();
    return server;
}

function build() {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/inbox/${CONVERSATION}`]}>
            <Routes>
                <Route path="/orgs/:orgId/inbox/:conversationId" element={<ConversationView />} />
                <Route path="/orgs/:orgId/inbox" element={<p>inbox</p>} />
            </Routes>
        </MemoryRouter>,
    );
}

function detailCalls(server: FakeServer): number {
    return server.calls.filter(
        (call) =>
            call.method === "GET" && call.url.endsWith(`/conversations/${CONVERSATION}`),
    ).length;
}

function messageCalls(server: FakeServer): number {
    return server.calls.filter(
        (call) =>
            call.method === "GET" &&
            call.url.includes(`/conversations/${CONVERSATION}/messages`),
    ).length;
}

const encoder = new TextEncoder();

function assignmentEvent(seq: number): string {
    return `id: ${seq}\nevent: assignment.changed\ndata: {"seq":${seq},"conversation_id":"conv_1","kind":"assignment.changed","payload":{"conversation_id":"conv_1","status":"transferred","assignee_id":null,"previous_assignee_id":"actor_1","target_department_id":"dep_1","actor_id":"actor_1"}}\n\n`;
}

function send(frame: string) {
    act(() => {
        streamController?.enqueue(encoder.encode(frame));
    });
}

function turnEvent(seq: number, kind: string, turnId: string, state: string): string {
    return `id: ${seq}\nevent: ${kind}\ndata: {"seq":${seq},"org_id":"org_1","conversation_id":"${CONVERSATION}","kind":"${kind}","payload":{"conversation_id":"${CONVERSATION}","turn_id":"${turnId}","state":"${state}"},"created_at":${Date.now()}}\n\n`;
}

function turnsCalls(server: FakeServer): number {
    return server.calls.filter(
        (call) =>
            call.method === "GET" &&
            call.url.includes(`/conversations/${CONVERSATION}/turns`),
    ).length;
}

function delay(ms: number): Promise<void> {
    return new Promise((resolve) => globalThis.setTimeout(resolve, ms));
}

beforeEach(() => {
    currentCanWrite = true;
    streamController = null;
    detailMode = { status: 200, body: conversation() };
    window.localStorage.clear();
    clearAvatarCache();
    clearAttachmentSources();
    clearPeopleCache();
    setToken("poph_test_token");
    currentSession = {
        token: "poph_teste",
        scope: "org",
        orgs: [{ id: ORG, name: "Aurora Clinic", slug: "aurora", status: "active" }],
        kind: "human",
        role: "manager",
        level: "write",
        user: {
            id: "actor_1",
            email: "marina@example.com",
            display_name: "Marina Souza",
            organizations: [],
        },
    };
    vi.stubGlobal("scrollTo", vi.fn());
});

afterEach(() => {
    clearAvatarCache();
    clearAttachmentSources();
    clearPeopleCache();
    setToken(null);
    vi.unstubAllGlobals();
});

describe("conversation view events", () => {
    it("reloads the detail and applies the new ownership when assignment.changed arrives", async () => {
        const server = install();
        build();

        expect(await screen.findByText("HUMAN MODE")).toBeInTheDocument();
        expect(screen.getByText("You took over this conversation")).toBeInTheDocument();
        expect(detailCalls(server)).toBe(1);

        detailMode = {
            status: 200,
            body: conversation({
                status: "transferred",
                assignee_id: null,
                version: 4,
            }),
        };
        send(assignmentEvent(40));

        await waitFor(() => {
            expect(detailCalls(server)).toBe(2);
        });
        expect(await screen.findByText("IN QUEUE")).toBeInTheDocument();
        expect(screen.getByText("Waiting for an attendant in the department")).toBeInTheDocument();
        expect(screen.queryByText("HUMAN MODE")).toBeNull();
    }, 15_000);

    it("reloads the detail and messages once when the event stream opens again", async () => {
        let events = 0;
        const server = install({
            events: () => {
                events += 1;
                if (events === 1) {
                    return {
                        status: 200,
                        stream: new ReadableStream<Uint8Array>({
                            start(controller) {
                                controller.close();
                            },
                        }),
                    };
                }
                return {
                    status: 200,
                    stream: new ReadableStream<Uint8Array>({
                        start() {},
                    }),
                };
            },
        });
        build();

        expect(await screen.findByText("HUMAN MODE")).toBeInTheDocument();
        await waitFor(() => expect(events).toBe(2), { timeout: 3000 });
        await waitFor(() => expect(detailCalls(server)).toBe(2));
        await waitFor(() => expect(messageCalls(server)).toBe(2));
        await delay(150);
        expect(detailCalls(server)).toBe(2);
        expect(messageCalls(server)).toBe(2);
    }, 15_000);

    it("shows the denied state when the assignment reload answers 403", async () => {
        const server = install();
        build();

        expect(await screen.findByText("HUMAN MODE")).toBeInTheDocument();
        detailMode = { status: 403, body: {} };
        send(assignmentEvent(41));

        expect(
            await screen.findByText("You do not have access to this department"),
        ).toBeInTheDocument();
        expect(detailCalls(server)).toBe(2);
        expect(screen.queryByText("HUMAN MODE")).toBeNull();
    }, 15_000);

    it("shows the access-lost state when the assignment reload answers 404", async () => {
        const server = install();
        build();

        expect(await screen.findByText("HUMAN MODE")).toBeInTheDocument();
        detailMode = { status: 404, body: {} };
        send(assignmentEvent(42));

        expect(
            await screen.findByText("You do not have access to this department"),
        ).toBeInTheDocument();
        expect(detailCalls(server)).toBe(2);
        expect(screen.queryByText("HUMAN MODE")).toBeNull();
    }, 15_000);

    it("coalesces a burst of assignment events into a single detail reload", async () => {
        const server = install();
        build();

        expect(await screen.findByText("HUMAN MODE")).toBeInTheDocument();
        expect(detailCalls(server)).toBe(1);

        for (const seq of [50, 51, 52, 53]) {
            send(assignmentEvent(seq));
            await delay(20);
        }

        await waitFor(() => {
            expect(detailCalls(server)).toBe(2);
        });
        await delay(350);
        expect(detailCalls(server)).toBe(2);
    }, 15_000);

    it("shows the running turn indicator from turn events and clears it on turn.finished", async () => {
        detailMode = {
            status: 200,
            body: conversation({ status: "open", assignee_id: null }),
        };
        install();
        build();

        expect(await screen.findByRole("heading", { level: 1, name: "Ana Paula" })).toBeInTheDocument();
        expect(screen.queryByText("Replying")).toBeNull();

        send(turnEvent(60, "turn.started", "turn_evt_1", "running"));

        expect(await screen.findByText("Replying")).toBeInTheDocument();

        send(turnEvent(61, "turn.finished", "turn_evt_1", "done"));

        await waitFor(() => {
            expect(screen.queryByText("Replying")).toBeNull();
        });
    }, 15_000);

    it("falls back to the turns poll while the event stream is not open", async () => {
        detailMode = {
            status: 200,
            body: conversation({ status: "open", assignee_id: null }),
        };
        const server = install({
            eventsStatus: 500,
            turns: [
                {
                    id: "turn_poll_1",
                    org_id: ORG,
                    conversation_id: CONVERSATION,
                    state: "running",
                    tools: [],
                    error: null,
                    started_at: 1_700_000_000_000,
                    finished_at: null,
                },
            ],
        });
        build();

        expect(await screen.findByText("Replying")).toBeInTheDocument();
        expect(turnsCalls(server)).toBeGreaterThan(0);
    }, 15_000);
});
