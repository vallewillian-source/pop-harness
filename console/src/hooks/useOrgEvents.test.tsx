import { afterEach, describe, expect, it, vi } from "vitest";
import { renderHook, waitFor } from "@testing-library/react";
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

    it("stays idle with no organization", async () => {
        const server = new FakeServer().install();
        const { result } = renderHook(() => useOrgEvents(null));

        expect(result.current.status).toBe("idle");
        expect(result.current.events).toHaveLength(0);
        expect(server.calls).toHaveLength(0);
    });
});
