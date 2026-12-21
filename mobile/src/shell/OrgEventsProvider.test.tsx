const mockFocusListeners = new Set<() => void>();

jest.mock("@console/platform", () => {
    const local = new Map<string, string>();
    const session = new Map<string, string>();
    const makeStorage = (values: Map<string, string>) => ({
        getItem: (key: string) => values.get(key) ?? null,
        setItem: (key: string, value: string) => {
            values.set(key, value);
        },
        removeItem: (key: string) => {
            values.delete(key);
        },
    });
    const active = {
        storage: makeStorage(local),
        [["session", "Storage"].join("")]: makeStorage(session),
        appFocus: {
            subscribe: (listener: () => void) => {
                mockFocusListeners.add(listener);
                return () => {
                    mockFocusListeners.delete(listener);
                };
            },
            isVisible: () => true,
        },
        documentLanguage: {
            get: () => "",
            set: () => undefined,
        },
        navigateHard: () => undefined,
        download: () => undefined,
        fetch: (input: RequestInfo | URL, init?: RequestInit) => globalThis.fetch(input, init),
        streamFetch: (input: RequestInfo | URL, init?: RequestInit) =>
            globalThis.fetch(input, init),
        apiBase: "",
        authBase: "",
    };
    return {
        configurePlatform: () => undefined,
        platform: () => active,
        sessionStore: () => active[["session", "Storage"].join("")],
        __pushFocus: () => {
            for (const listener of [...mockFocusListeners]) listener();
        },
        __resetFocus: () => {
            mockFocusListeners.clear();
        },
    };
});

jest.mock(
    "vitest",
    () => {
        const originals = new Map<string, { present: boolean; value: unknown }>();
        return {
            vi: {
                fn: jest.fn,
                stubGlobal(name: string, value: unknown) {
                    if (!originals.has(name)) {
                        originals.set(name, {
                            present: name in globalThis,
                            value: (globalThis as Record<string, unknown>)[name],
                        });
                    }
                    (globalThis as Record<string, unknown>)[name] = value;
                },
                unstubAllGlobals() {
                    for (const [name, entry] of originals) {
                        if (entry.present) {
                            (globalThis as Record<string, unknown>)[name] = entry.value;
                        } else {
                            delete (globalThis as Record<string, unknown>)[name];
                        }
                    }
                    originals.clear();
                },
            },
        };
    },
    { virtual: true },
);

import { Text } from "react-native";
import { render, screen, waitFor } from "@testing-library/react-native";
import { FakeServer } from "@console/testing/server";
import { vi } from "vitest";
import { OrgEventsProvider, useOrgEventsContext } from "./OrgEventsProvider";

jest.mock("../session", () => ({
    useSession: () => ({
        session: {
            token: "poph_shell_token",
            user: { id: "usr_shell", display_name: "Ana", email: "ana@example.com" },
            orgs: [],
            role: "operator",
            level: "write",
            kind: "human",
            scope: "org",
        },
    }),
}));

type InboxItem = {
    id: string;
    org_id: string;
    agent_id: string | null;
    channel: string;
    status: string;
    external_peer: string;
    target_department_id: string | null;
    assignee_id: string | null;
    version: number;
    created_at: number;
    updated_at: number;
    unread?: number;
};

function inboxItem(overrides: Partial<InboxItem> & { id: string }): InboxItem {
    return {
        org_id: "shell_org",
        agent_id: null,
        channel: "whatsapp",
        status: "open",
        external_peer: "5511999990000",
        target_department_id: "dep_1",
        assignee_id: null,
        version: 1,
        created_at: 1,
        updated_at: 1,
        unread: 0,
        ...overrides,
    };
}

type InternalItem = {
    id: string;
    org_id: string;
    channel: string;
    title: string | null;
    type: string;
    created_by: string | null;
    participants: Array<{ actor_id: string; role: string; added_at: number }>;
    created_at: number;
    updated_at: number;
    last_message_at: number | null;
    unread?: number;
    event_seq?: number;
};

function internalItem(overrides: Partial<InternalItem> & { id: string }): InternalItem {
    return {
        org_id: "shell_org",
        channel: "internal",
        title: null,
        type: "direct",
        created_by: "user:other",
        participants: [],
        created_at: 1,
        updated_at: 1,
        last_message_at: null,
        unread: 0,
        event_seq: 0,
        ...overrides,
    };
}

interface HeldStream {
    open(): ReadableStream<Uint8Array>;
    send(frame: string): void;
    active(): number;
}

function heldStream(): HeldStream {
    const controllers = new Set<ReadableStreamDefaultController<Uint8Array>>();
    const encoder = new TextEncoder();
    return {
        open() {
            let own: ReadableStreamDefaultController<Uint8Array> | null = null;
            return new ReadableStream<Uint8Array>({
                start(controller) {
                    own = controller;
                    controllers.add(controller);
                },
                cancel() {
                    if (own !== null) controllers.delete(own);
                },
            });
        },
        send(frame: string) {
            const encoded = encoder.encode(frame);
            for (const controller of [...controllers]) {
                try {
                    controller.enqueue(encoded);
                } catch {
                    controllers.delete(controller);
                }
            }
        },
        active: () => controllers.size,
    };
}

function eventFrame(
    orgId: string,
    id: number,
    kind: string,
    conversationId: string,
    payload: Record<string, unknown>,
): string {
    const envelope = JSON.stringify({
        seq: id,
        org_id: orgId,
        conversation_id: conversationId,
        kind,
        payload,
        created_at: 1_700_000_000_000 + id,
    });
    return `id: ${id}\nevent: ${kind}\ndata: ${envelope}\n\n`;
}

function Consumer({ suffix = "a" }: { suffix?: string }) {
    const context = useOrgEventsContext();
    return (
        <>
            <Text testID={`inbox-unread-${suffix}`}>{String(context.inboxUnread)}</Text>
            <Text testID={`internal-unread-${suffix}`}>{String(context.internalUnread)}</Text>
            <Text testID={`event-count-${suffix}`}>{String(context.events.length)}</Text>
            <Text testID={`stream-status-${suffix}`}>{context.status}</Text>
        </>
    );
}

function providerTree(orgId: string, focusGraceMs?: number) {
    return (
        <OrgEventsProvider orgId={orgId} focusGraceMs={focusGraceMs}>
            <Consumer suffix="a" />
            <Consumer suffix="b" />
        </OrgEventsProvider>
    );
}

function textOf(testID: string): string {
    const node = screen.getByTestId(testID);
    const child = node.props.children;
    return typeof child === "string" ? child : String(child);
}

function platformMock(): { __pushFocus(): void; __resetFocus(): void } {
    return jest.requireMock("@console/platform") as {
        __pushFocus(): void;
        __resetFocus(): void;
    };
}

beforeEach(() => {
    platformMock().__resetFocus();
});

afterEach(() => {
    vi.unstubAllGlobals();
});

describe("OrgEventsProvider", () => {
    it("opens one events stream for the org and refreshes the inbox badge from events", async () => {
        const org = "shell_org_inbox";
        const stream = heldStream();
        let unreadItems: InboxItem[] = [];
        const server = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${org}/conversations?limit=200&unread=true`, () => ({
                status: 200,
                body: { items: unreadItems, next_cursor: null },
            }))
            .respond("GET", `/admin/v1/orgs/${org}/internal-conversations?limit=200`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${org}/events`, () => ({
                status: 200,
                stream: stream.open(),
            }))
            .install();

        const view = await render(providerTree(org));
        await waitFor(() => expect(textOf("inbox-unread-a")).toBe("0"));
        await waitFor(() => expect(textOf("stream-status-a")).toBe("open"));
        expect(server.callsFor("GET", `/admin/v1/orgs/${org}/events`)).toHaveLength(1);

        const mine = inboxItem({
            id: "conv_mine",
            assignee_id: "user:usr_shell",
            status: "open",
            unread: 2,
        });
        unreadItems = [mine];
        stream.send(
            eventFrame(org, 1, "message.created", "conv_mine", { direction: "in" }),
        );
        await waitFor(() => expect(textOf("inbox-unread-a")).toBe("1"), {
            timeout: 3000,
        });
        expect(textOf("event-count-a")).toBe("1");
        expect(server.callsFor("GET", `/admin/v1/orgs/${org}/events`)).toHaveLength(1);

        const queued = inboxItem({
            id: "conv_queue",
            status: "transferred",
            assignee_id: null,
            unread: 1,
        });
        unreadItems = [mine, queued];
        stream.send(
            eventFrame(org, 2, "message.created", "conv_queue", { direction: "in" }),
        );
        await waitFor(() => expect(textOf("inbox-unread-a")).toBe("2"), {
            timeout: 3000,
        });

        const aiOwned = inboxItem({
            id: "conv_ai",
            status: "open",
            assignee_id: null,
            unread: 1,
        });
        unreadItems = [aiOwned];
        stream.send(eventFrame(org, 3, "read.updated", "conv_mine", { actor_id: "usr_shell" }));
        await waitFor(() => expect(textOf("inbox-unread-a")).toBe("0"), {
            timeout: 3000,
        });

        expect(server.callsFor("GET", `/admin/v1/orgs/${org}/events`)).toHaveLength(1);
        view.unmount();
    });

    it("seeds internal unread from the list and applies only new internal events", async () => {
        const org = "shell_org_internal";
        const stream = heldStream();
        const server = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${org}/conversations?limit=200&unread=true`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${org}/internal-conversations?limit=200`, {
                status: 200,
                body: {
                    items: [internalItem({ id: "int_1", unread: 1, event_seq: 5 })],
                    next_cursor: null,
                },
            })
            .respond("GET", `/admin/v1/orgs/${org}/events`, () => ({
                status: 200,
                stream: stream.open(),
            }))
            .install();

        const view = await render(providerTree(org));
        await waitFor(() => expect(textOf("internal-unread-a")).toBe("1"));
        expect(server.callsFor("GET", `/admin/v1/orgs/${org}/events`)).toHaveLength(1);

        stream.send(
            eventFrame(org, 4, "message.created", "int_1", {
                channel: "internal",
                author_id: "user:other",
            }),
        );
        stream.send(
            eventFrame(org, 6, "message.created", "int_1", {
                channel: "internal",
                author_id: "user:usr_shell",
            }),
        );
        stream.send(
            eventFrame(org, 7, "message.created", "int_2", {
                channel: "internal",
                author_id: "user:other",
            }),
        );
        await waitFor(() => expect(textOf("internal-unread-a")).toBe("2"), {
            timeout: 3000,
        });

        stream.send(
            eventFrame(org, 8, "read.updated", "int_1", {
                channel: "internal",
                actor_id: "user:usr_shell",
            }),
        );
        await waitFor(() => expect(textOf("internal-unread-a")).toBe("1"), {
            timeout: 3000,
        });

        view.unmount();
    });

    it("reconnects the single stream on app focus after the grace window", async () => {
        const org = "shell_org_focus";
        const stream = heldStream();
        const server = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${org}/conversations?limit=200&unread=true`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${org}/internal-conversations?limit=200`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${org}/events`, () => ({
                status: 200,
                stream: stream.open(),
            }))
            .install();

        const view = await render(providerTree(org, 0));
        await waitFor(() => expect(textOf("stream-status-a")).toBe("open"));
        expect(server.callsFor("GET", `/admin/v1/orgs/${org}/events`)).toHaveLength(1);

        platformMock().__pushFocus();
        await waitFor(
            () => expect(server.callsFor("GET", `/admin/v1/orgs/${org}/events`)).toHaveLength(2),
            { timeout: 3000 },
        );
        view.unmount();
    });

    it("stays quiet on an early focus event inside the grace window", async () => {
        const org = "shell_org_focus_grace";
        const stream = heldStream();
        const server = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${org}/conversations?limit=200&unread=true`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${org}/internal-conversations?limit=200`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${org}/events`, () => ({
                status: 200,
                stream: stream.open(),
            }))
            .install();

        const view = await render(providerTree(org, 60_000));
        await waitFor(() => expect(textOf("stream-status-a")).toBe("open"));
        platformMock().__pushFocus();
        await new Promise((resolve) => setTimeout(resolve, 50));
        expect(server.callsFor("GET", `/admin/v1/orgs/${org}/events`)).toHaveLength(1);
        view.unmount();
    });
});
