import { afterEach, describe, expect, it, vi } from "vitest";
import { act, renderHook, waitFor } from "@testing-library/react";
import { FakeServer, textStream } from "../testing/server";
import { useOrgEvents, unreadAfterEvent, type UseOrgEventsOptions } from "./useOrgEvents";
import type { OrgEvent } from "../api/events";

const encoder = new TextEncoder();

function heldStream(chunks: string[], onCancel?: () => void): ReadableStream<Uint8Array> {
    return new ReadableStream<Uint8Array>({
        start(controller) {
            for (const chunk of chunks) controller.enqueue(encoder.encode(chunk));
        },
        cancel() {
            onCancel?.();
        },
    });
}

type ManualStream = {
    stream: ReadableStream<Uint8Array>;
    push: (frame: string) => void;
    cancelled: () => boolean;
};

function manualStream(): ManualStream {
    let controller: ReadableStreamDefaultController<Uint8Array> | null = null;
    let cancelled = false;
    const stream = new ReadableStream<Uint8Array>({
        start(value) {
            controller = value;
        },
        cancel() {
            cancelled = true;
        },
    });
    return {
        stream,
        push: (frame) => controller?.enqueue(encoder.encode(frame)),
        cancelled: () => cancelled,
    };
}

function messageFrame(id: number, conversation: string, direction: string = "in"): string {
    return `id: ${id}\nevent: message.created\ndata: {"conversation_id":"${conversation}","direction":"${direction}"}\n\n`;
}

function holdUntilAbort(): UseOrgEventsOptions["delay"] {
    return (_delayMs, signal) =>
        new Promise<void>((resolve) => {
            if (signal.aborted) {
                resolve();
                return;
            }
            signal.addEventListener("abort", () => resolve(), { once: true });
        });
}

function event(
    id: number,
    kind: string,
    data: Record<string, unknown>,
    conversationId: string | null = null,
): OrgEvent {
    return { id, kind, conversationId, data };
}

afterEach(() => {
    vi.unstubAllGlobals();
});

describe("unreadAfterEvent", () => {
    it("counts only the inbound message of a conversation", () => {
        const afterInbound = unreadAfterEvent(
            {},
            event(1, "message.created", { direction: "in" }, "conv_1"),
        );
        expect(afterInbound).toEqual({ conv_1: 1 });

        const afterOutbound = unreadAfterEvent(
            afterInbound,
            event(2, "message.created", { direction: "out" }, "conv_1"),
        );
        expect(afterOutbound).toEqual({ conv_1: 1 });
    });

    it("ignores an event with no conversation and an unknown event", () => {
        const unread = { conv_1: 2 };
        expect(unreadAfterEvent(unread, event(3, "message.created", { direction: "in" }))).toBe(
            unread,
        );
        expect(unreadAfterEvent(unread, event(4, "custom.happened", {}, "conv_1"))).toBe(unread);
    });

    it("clears the counter on a read by the same actor and keeps another actor's read", () => {
        const unread = { conv_1: 3, conv_2: 2 };
        const foreign = unreadAfterEvent(
            unread,
            event(5, "read.updated", { actor_id: "other" }, "conv_1"),
            "me",
        );
        expect(foreign).toBe(unread);

        const mine = unreadAfterEvent(
            unread,
            event(6, "read.updated", { actor_id: "me" }, "conv_1"),
            "me",
        );
        expect(mine).toEqual({ conv_2: 2 });
    });
});

describe("useOrgEvents", () => {
    it("delivers the events in order, keeps the cursor and counts unread per conversation", async () => {
        const server = new FakeServer()
            .respond("GET", "/events", {
                status: 200,
                stream: textStream([
                    'id: 1\nevent: message.created\ndata: {"conversation_id":"conv_a","direction":"in"}\n\n',
                    'id: 2\nevent: message.created\ndata: {"conversation_id":"conv_a","direction":"out"}\n\n',
                    'id: 3\nevent: message.created\ndata: {"conversation_id":"conv_b","direction":"in"}\n\n',
                    'id: 4\nevent: custom.happened\ndata: {"value":1}\n\n',
                ]),
            })
            .install();

        const { result, unmount } = renderHook(() =>
            useOrgEvents("org_1", { loadUnread: false, delay: holdUntilAbort() }),
        );

        await waitFor(() => expect(result.current.events).toHaveLength(4));
        expect(result.current.events.map((item) => item.kind)).toEqual([
            "message.created",
            "message.created",
            "message.created",
            "custom.happened",
        ]);
        expect(result.current.lastEventId).toBe(4);
        expect(result.current.unread).toEqual({ conv_a: 1, conv_b: 1 });
        expect(result.current.unreadTotal).toBe(2);
        expect(["open", "retrying"]).toContain(result.current.status);

        unmount();
        expect(server.callsFor("GET", "/admin/v1/orgs/org_1/events")).toHaveLength(1);
    });

    it("starts from the server unread counts and clears one conversation on reset", async () => {
        const server = new FakeServer()
            .respond("GET", "/conversations", {
                status: 200,
                body: {
                    items: [
                        { id: "conv_a", unread: 3 },
                        { id: "conv_b", unread: 2 },
                    ],
                    next_cursor: null,
                },
            })
            .respond("GET", "/events", { status: 200, stream: heldStream([]) })
            .install();

        const { result, unmount } = renderHook(() =>
            useOrgEvents("org_1", { delay: holdUntilAbort() }),
        );

        await waitFor(() => expect(result.current.unreadTotal).toBe(5));
        expect(server.callsFor("GET", "/admin/v1/orgs/org_1/conversations")).toHaveLength(1);

        result.current.resetUnread("conv_a");
        await waitFor(() => expect(result.current.unread).toEqual({ conv_b: 2 }));

        result.current.resetUnread();
        await waitFor(() => expect(result.current.unreadTotal).toBe(0));

        unmount();
    });

    it("cancels the feed when the hook unmounts", async () => {
        let cancelled = false;
        const server = new FakeServer()
            .respond("GET", "/events", {
                status: 200,
                stream: heldStream([], () => {
                    cancelled = true;
                }),
            })
            .install();

        const { unmount } = renderHook(() =>
            useOrgEvents("org_1", { loadUnread: false, delay: holdUntilAbort() }),
        );

        await waitFor(() => expect(server.callsFor("GET", "/events")).toHaveLength(1));
        unmount();

        await waitFor(() => expect(cancelled).toBe(true));
        expect(server.callsFor("GET", "/events")).toHaveLength(1);
    });

    it("abandons the previous organization and opens the feed of the new one", async () => {
        let firstCancelled = false;
        const server = new FakeServer()
            .respond("GET", "/orgs/org_1/events", {
                status: 200,
                stream: heldStream([], () => {
                    firstCancelled = true;
                }),
            })
            .respond("GET", "/orgs/org_2/events", { status: 200, stream: heldStream([]) })
            .install();

        const { result, rerender, unmount } = renderHook(
            ({ org }: { org: string }) =>
                useOrgEvents(org, { loadUnread: false, delay: holdUntilAbort() }),
            { initialProps: { org: "org_1" } },
        );

        await waitFor(() => expect(result.current.status).toBe("open"));
        rerender({ org: "org_2" });

        await waitFor(() =>
            expect(server.callsFor("GET", "/admin/v1/orgs/org_2/events")).toHaveLength(1),
        );
        await waitFor(() => expect(firstCancelled).toBe(true));
        expect(server.callsFor("GET", "/admin/v1/orgs/org_1/events")).toHaveLength(1);

        unmount();
    });

    it("shares one stream for every subscriber of the same organization until the last unmount", async () => {
        const source = manualStream();
        const server = new FakeServer()
            .respond("GET", "/events", { status: 200, stream: source.stream })
            .install();
        const deliveries: string[][] = [[], [], [], []];
        const hooks = [0, 1, 2, 3].map((index) =>
            renderHook(() =>
                useOrgEvents("org_1", {
                    loadUnread: false,
                    delay: holdUntilAbort(),
                    onEvent: (item) => deliveries[index]!.push(`${item.id}:${item.kind}`),
                }),
            ),
        );

        await waitFor(() =>
            expect(server.callsFor("GET", "/admin/v1/orgs/org_1/events").length).toBeGreaterThan(0),
        );
        expect(server.callsFor("GET", "/admin/v1/orgs/org_1/events")).toHaveLength(1);

        act(() => {
            source.push(messageFrame(1, "conv_a"));
        });
        await waitFor(() => {
            for (const hook of hooks) {
                expect(hook.result.current.events.map((item) => item.id)).toEqual([1]);
                expect(hook.result.current.lastEventId).toBe(1);
                expect(hook.result.current.unread).toEqual({ conv_a: 1 });
            }
        });
        expect(deliveries).toEqual([
            ["1:message.created"],
            ["1:message.created"],
            ["1:message.created"],
            ["1:message.created"],
        ]);

        hooks[0]!.unmount();
        hooks[1]!.unmount();
        hooks[2]!.unmount();
        act(() => {
            source.push(messageFrame(2, "conv_a", "out"));
        });
        await waitFor(() =>
            expect(hooks[3]!.result.current.events.map((item) => item.id)).toEqual([1, 2]),
        );
        expect(deliveries[3]).toEqual(["1:message.created", "2:message.created"]);
        expect(deliveries[0]).toEqual(["1:message.created"]);
        expect(source.cancelled()).toBe(false);
        expect(server.callsFor("GET", "/events")).toHaveLength(1);

        hooks[3]!.unmount();
        await waitFor(() => expect(source.cancelled()).toBe(true));
        expect(server.callsFor("GET", "/events")).toHaveLength(1);
    });

    it("isolates organizations and restarts only the reconnected shared stream", async () => {
        const firstOrgStreams = [manualStream(), manualStream()];
        const secondOrgStream = manualStream();
        let firstOrgCalls = 0;
        const server = new FakeServer()
            .respond("GET", "/orgs/org_1/events", () => {
                const source = firstOrgStreams[Math.min(firstOrgCalls, 1)]!;
                firstOrgCalls += 1;
                return { status: 200, stream: source.stream };
            })
            .respond("GET", "/orgs/org_2/events", { status: 200, stream: secondOrgStream.stream })
            .install();
        const firstDeliveries: number[][] = [[], []];
        const secondDeliveries: number[] = [];
        const firstHooks = [0, 1].map((index) =>
            renderHook(() =>
                useOrgEvents("org_1", {
                    loadUnread: false,
                    delay: holdUntilAbort(),
                    onEvent: (item) => firstDeliveries[index]!.push(item.id),
                }),
            ),
        );
        const secondHook = renderHook(() =>
            useOrgEvents("org_2", {
                loadUnread: false,
                delay: holdUntilAbort(),
                onEvent: (item) => secondDeliveries.push(item.id),
            }),
        );

        await waitFor(() =>
            expect(server.callsFor("GET", "/admin/v1/orgs/org_1/events").length).toBeGreaterThan(0),
        );
        expect(server.callsFor("GET", "/admin/v1/orgs/org_1/events")).toHaveLength(1);
        await waitFor(() =>
            expect(server.callsFor("GET", "/admin/v1/orgs/org_2/events").length).toBeGreaterThan(0),
        );
        expect(server.callsFor("GET", "/admin/v1/orgs/org_2/events")).toHaveLength(1);

        act(() => {
            firstOrgStreams[0]!.push(messageFrame(5, "conv_a"));
        });
        await waitFor(() => {
            for (const hook of firstHooks) {
                expect(hook.result.current.events.map((item) => item.id)).toEqual([5]);
            }
        });
        expect(secondHook.result.current.events).toHaveLength(0);
        expect(secondDeliveries).toEqual([]);

        act(() => {
            firstHooks[0]!.result.current.reconnect();
        });
        await waitFor(() =>
            expect(server.callsFor("GET", "/admin/v1/orgs/org_1/events")).toHaveLength(2),
        );
        const firstOrgRequests = server.callsFor("GET", "/admin/v1/orgs/org_1/events");
        expect(firstOrgRequests[1]?.headers["last-event-id"]).toBe("5");
        await waitFor(() => expect(firstOrgStreams[0]!.cancelled()).toBe(true));
        expect(server.callsFor("GET", "/admin/v1/orgs/org_2/events")).toHaveLength(1);
        expect(secondOrgStream.cancelled()).toBe(false);

        act(() => {
            firstOrgStreams[1]!.push(messageFrame(6, "conv_a"));
        });
        await waitFor(() => {
            for (const hook of firstHooks) {
                expect(hook.result.current.events.map((item) => item.id)).toEqual([5, 6]);
            }
        });
        expect(firstDeliveries).toEqual([
            [5, 6],
            [5, 6],
        ]);
        expect(secondDeliveries).toEqual([]);

        firstHooks[0]!.unmount();
        firstHooks[1]!.unmount();
        await waitFor(() => expect(firstOrgStreams[1]!.cancelled()).toBe(true));
        secondHook.unmount();
        await waitFor(() => expect(secondOrgStream.cancelled()).toBe(true));
    });

    it("keeps the shared stream for an organization while another hook moves to a new organization", async () => {
        const firstOrgStream = manualStream();
        const secondOrgStream = manualStream();
        const server = new FakeServer()
            .respond("GET", "/orgs/org_1/events", { status: 200, stream: firstOrgStream.stream })
            .respond("GET", "/orgs/org_2/events", { status: 200, stream: secondOrgStream.stream })
            .install();
        const firstEvents: number[] = [];
        const secondEvents: number[] = [];
        const switching = renderHook(
            ({ org }: { org: string }) =>
                useOrgEvents(org, {
                    loadUnread: false,
                    delay: holdUntilAbort(),
                    onEvent: (item) => {
                        if (org === "org_1") firstEvents.push(item.id);
                        else secondEvents.push(item.id);
                    },
                }),
            { initialProps: { org: "org_1" } },
        );
        const staying = renderHook(() =>
            useOrgEvents("org_1", {
                loadUnread: false,
                delay: holdUntilAbort(),
                onEvent: (item) => firstEvents.push(item.id),
            }),
        );

        await waitFor(() =>
            expect(server.callsFor("GET", "/admin/v1/orgs/org_1/events").length).toBeGreaterThan(0),
        );
        expect(server.callsFor("GET", "/admin/v1/orgs/org_1/events")).toHaveLength(1);
        switching.rerender({ org: "org_2" });
        await waitFor(() =>
            expect(server.callsFor("GET", "/admin/v1/orgs/org_2/events")).toHaveLength(1),
        );
        expect(firstOrgStream.cancelled()).toBe(false);

        act(() => {
            firstOrgStream.push(messageFrame(1, "conv_a"));
        });
        await waitFor(() =>
            expect(staying.result.current.events.map((item) => item.id)).toEqual([1]),
        );
        expect(switching.result.current.events).toHaveLength(0);

        act(() => {
            secondOrgStream.push(messageFrame(2, "conv_b"));
        });
        await waitFor(() =>
            expect(switching.result.current.events.map((item) => item.id)).toEqual([2]),
        );
        expect(staying.result.current.events.map((item) => item.id)).toEqual([1]);
        expect(switching.result.current.events.map((item) => item.conversationId)).toEqual([
            "conv_b",
        ]);
        expect(firstEvents).toEqual([1]);
        expect(secondEvents).toEqual([2]);

        staying.unmount();
        await waitFor(() => expect(firstOrgStream.cancelled()).toBe(true));
        switching.unmount();
        await waitFor(() => expect(secondOrgStream.cancelled()).toBe(true));
    });

    it("counts each stream open so consumers resync when the feed reopens", async () => {
        const first = manualStream();
        const second = manualStream();
        let requests = 0;
        const server = new FakeServer()
            .respond("GET", "/events", () => {
                const source = requests === 0 ? first : second;
                requests += 1;
                return { status: 200, stream: source.stream };
            })
            .install();
        const { result, unmount } = renderHook(() =>
            useOrgEvents("org_1", { loadUnread: false, delay: holdUntilAbort() }),
        );

        await waitFor(() => expect(result.current.status).toBe("open"));
        expect(result.current.openGeneration).toBe(1);
        const firstCall = server.callsFor("GET", "/events")[0];
        expect(firstCall?.url).toContain("?from=head");

        act(() => {
            first.push(messageFrame(3, "conv_a"));
        });
        await waitFor(() => expect(result.current.lastEventId).toBe(3));

        act(() => {
            result.current.reconnect();
        });

        await waitFor(() => expect(server.callsFor("GET", "/events")).toHaveLength(2));
        await waitFor(() => expect(result.current.openGeneration).toBe(2));
        const secondCall = server.callsFor("GET", "/events")[1];
        expect(secondCall?.url).not.toContain("from=head");
        expect(secondCall?.headers["last-event-id"]).toBe("3");
        unmount();
    });

    it("stays idle with no organization", async () => {
        const server = new FakeServer().install();
        const { result } = renderHook(() => useOrgEvents(null));

        expect(result.current.status).toBe("idle");
        expect(result.current.events).toHaveLength(0);
        expect(server.calls).toHaveLength(0);
    });
});
