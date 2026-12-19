import { act, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { MemoryRouter } from "react-router-dom";
import { FakeServer } from "../../testing/server";
import { ThemeProvider } from "../../ui/theme";
import { buildDocumentTitle, getUnreadMineCount, useDocumentTitle } from "../../ui/documentTitle";
import { GuardChangesProvider } from "../GuardChanges";
import { Shell } from "./Shell";

const ORG = "org_1";
const ACTOR_ID = "user:usr_ana";

const sessionState = vi.hoisted(() => ({
    session: {
        token: "poph_test",
        scope: "org",
        orgs: [{ id: "org_1", name: "Old Shop", slug: "old-shop", status: "active" }],
        kind: "human",
        role: "operator",
        level: "write",
        user: {
            id: "usr_ana",
            email: "ana@example.com",
            display_name: "Ana",
            organizations: [],
        },
    },
}));

vi.mock("../../session/Session", () => ({
    useSession: () => ({
        session: sessionState.session,
        signOut: () => undefined,
        canAdmin: false,
        canWrite: true,
        memberships: [],
        switching: false,
        switchOrganization: async () => undefined,
    }),
}));

const HEALTH = {
    status: "ok",
    version: "0.4.2",
    uptime_seconds: 10,
    databases: { harness: 1, rag: 1 },
};

function assignedConversation(id: string) {
    return {
        id,
        org_id: ORG,
        agent_id: "agent_1",
        channel: "whatsapp",
        status: "open",
        external_peer: "5511999990000",
        client_name: id,
        summary: null,
        target_department_id: null,
        assignee_id: ACTOR_ID,
        version: 1,
        created_at: 1,
        updated_at: 1,
        last_message_at: 1,
        unread: 1,
    };
}

function eventFeed() {
    const controllers = new Set<ReadableStreamDefaultController<Uint8Array>>();
    const encoder = new TextEncoder();
    const open = () => {
        let controller: ReadableStreamDefaultController<Uint8Array> | null = null;
        return new ReadableStream<Uint8Array>({
            start(active) {
                controller = active;
                controllers.add(active);
            },
            cancel() {
                if (controller !== null) controllers.delete(controller);
            },
        });
    };
    const send = (frame: string) => {
        const encoded = encoder.encode(frame);
        for (const controller of controllers) controller.enqueue(encoded);
    };
    return { open, send };
}

function messageFrame(id: number, conversationId: string, createdAt = Date.now()) {
    const payload = {
        conversation_id: conversationId,
        message_id: `msg_${id}`,
        direction: "in",
        role: "user",
        origin: "customer",
        author_id: "user:customer",
    };
    const envelope = JSON.stringify({
        seq: id,
        org_id: ORG,
        conversation_id: conversationId,
        kind: "message.created",
        payload,
        created_at: createdAt,
    });
    return `id: ${id}\nevent: message.created\ndata: ${envelope}\n\n`;
}

function decisionResponse(notify: boolean, conversationId: string) {
    return notify
        ? {
              notify: true,
              notification: {
                  version: 1,
                  kind: "message.created",
                  title: "New message",
                  body: "Support · WhatsApp",
                  org_id: ORG,
                  conversation_id: conversationId,
                  department: "Support",
                  channel: "whatsapp",
                  url: `/orgs/${ORG}/inbox/${conversationId}`,
              },
          }
        : { notify: false };
}

function createServer(initialMineUnread: number, notify = true) {
    const feed = eventFeed();
    let mineUnread = initialMineUnread;
    const server = new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/notifications/events/`, () => ({
            status: 200,
            body: decisionResponse(notify, "c1"),
        }))
        .respond("GET", "/healthz", { status: 200, body: HEALTH })
        .respond("GET", `/admin/v1/orgs/${ORG}/agents`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/conversations/department-counts`, {
            status: 200,
            body: { departments: [] },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/conversations?limit=200&assignee=me&unread=true`, () => ({
            status: 200,
            body: {
                items: Array.from({ length: mineUnread }, (_, index) =>
                    assignedConversation(`unread_${index}`),
                ),
                next_cursor: null,
            },
        }))
        .respond("GET", `/admin/v1/orgs/${ORG}/conversations?limit=200&assignee=me`, {
            status: 200,
            body: { items: [assignedConversation("c1")], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/conversations?limit=1`, () => ({
            status: 200,
            body: {
                items: [],
                next_cursor: null,
                counts: { all: 0, queue: 0, mine: 0, ai: 0, unread: mineUnread, closed: 0 },
            },
        }))
        .respond("GET", `/admin/v1/orgs/${ORG}/conversations?limit=20`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/events`, () => ({
            status: 200,
            stream: feed.open(),
        }))
        .respond("GET", `/admin/v1/orgs/${ORG}/knowledge`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/products`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/integrations`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}`, {
            status: 200,
            body: { id: ORG, name: "Old Shop", slug: "old-shop", status: "active" },
        })
        .install();
    return {
        server,
        feed,
        setMineUnread(next: number) {
            mineUnread = next;
        },
    };
}

function installAudio() {
    const starts: number[] = [];
    const context = {
        currentTime: 0,
        destination: {},
        state: "running",
        createOscillator: () => ({
            type: "sine",
            frequency: { value: 0 },
            connect: vi.fn(),
            start: vi.fn((when: number) => {
                starts.push(when);
            }),
            stop: vi.fn(),
        }),
        createGain: () => ({
            gain: {
                setValueAtTime: vi.fn(),
                exponentialRampToValueAtTime: vi.fn(),
            },
            connect: vi.fn(),
        }),
        resume: vi.fn(async () => undefined),
        close: vi.fn(async () => undefined),
    };
    vi.stubGlobal(
        "AudioContext",
        vi.fn(function StubAudioContext() {
            return context;
        }),
    );
    return { starts, context };
}

function TitleProbe() {
    useDocumentTitle();
    return null;
}

function tree(path: string) {
    return (
        <MemoryRouter initialEntries={[path]}>
            <ThemeProvider>
                <GuardChangesProvider>
                    <TitleProbe />
                    <Shell>
                        <p>Screen content</p>
                    </Shell>
                </GuardChangesProvider>
            </ThemeProvider>
        </MemoryRouter>
    );
}

beforeEach(() => {
    window.localStorage.clear();
    window.sessionStorage.clear();
    document.title = "";
});

afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    window.localStorage.clear();
    window.sessionStorage.clear();
    document.title = "";
});

describe("shell notifications", () => {
    it("prefixes the title with the unread mine count, refreshes on events and clears on unmount", async () => {
        const { server, feed, setMineUnread } = createServer(2, false);
        const view = render(tree(`/orgs/${ORG}/inbox`));

        await waitFor(() => {
            expect(document.title).toBe(buildDocumentTitle(`/orgs/${ORG}/inbox`, "POP Harness", 2));
        });
        expect(document.title.startsWith("(2) ")).toBe(true);
        expect(server.callsFor("GET", `/admin/v1/orgs/${ORG}/events`)).toHaveLength(1);
        await waitFor(() => {
            expect(
                server.calls.filter((call) => call.url.includes("assignee=me&unread=true")),
            ).toHaveLength(1);
        });

        setMineUnread(3);
        act(() => {
            feed.send(messageFrame(1, "c1"));
        });

        await waitFor(() => {
            expect(document.title).toBe(buildDocumentTitle(`/orgs/${ORG}/inbox`, "POP Harness", 3));
        });
        expect(server.callsFor("GET", `/admin/v1/orgs/${ORG}/events`)).toHaveLength(1);

        setMineUnread(0);
        act(() => {
            feed.send(messageFrame(2, "c1"));
        });
        await waitFor(() => {
            expect(document.title).toBe(buildDocumentTitle(`/orgs/${ORG}/inbox`, "POP Harness", 0));
        });
        expect(document.title.startsWith("(")).toBe(false);

        view.unmount();
        expect(getUnreadMineCount()).toBe(0);
    });

    it("chimes once through the single events stream for my unseen conversation", async () => {
        const { server, feed } = createServer(0);
        const audio = installAudio();
        render(tree(`/orgs/${ORG}/inbox/other`));

        await waitFor(() => {
            expect(server.callsFor("GET", `/admin/v1/orgs/${ORG}/events`)).toHaveLength(1);
        });
        act(() => {
            window.dispatchEvent(new Event("pointerdown"));
        });
        act(() => {
            feed.send(messageFrame(10, "c1"));
        });

        await waitFor(() => {
            expect(audio.starts).toHaveLength(1);
        });
        expect(server.callsFor("GET", `/admin/v1/orgs/${ORG}/events`)).toHaveLength(1);
    });

    it("does not chime when the decision route answers notify false", async () => {
        const { server, feed } = createServer(0, false);
        const audio = installAudio();
        render(tree(`/orgs/${ORG}/inbox/other`));

        await waitFor(() => {
            expect(server.callsFor("GET", `/admin/v1/orgs/${ORG}/events`)).toHaveLength(1);
        });
        act(() => {
            window.dispatchEvent(new Event("pointerdown"));
        });
        act(() => {
            feed.send(messageFrame(11, "c1"));
        });
        await waitFor(() => {
            expect(
                server.callsFor("GET", `/admin/v1/orgs/${ORG}/notifications/events/11`),
            ).toHaveLength(1);
        });
        await act(async () => {
            for (let index = 0; index < 12; index += 1) await Promise.resolve();
        });

        expect(audio.starts).toHaveLength(0);
    });
});
