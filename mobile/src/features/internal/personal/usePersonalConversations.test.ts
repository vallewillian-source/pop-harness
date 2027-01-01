const mockFocusListeners = new Set<() => void>();
const mockOrgEvents = {
    events: [] as import("@console/api/events").OrgEvent[],
    status: "open" as "idle" | "connecting" | "open" | "retrying" | "failed",
    openGeneration: 1,
    reconnect: jest.fn(),
    resetInternalUnread: jest.fn(),
};

jest.mock("@console/platform", () => ({
    platform: () => ({
        storage: { getItem: () => null, setItem: () => undefined, removeItem: () => undefined },
        appFocus: {
            subscribe: (listener: () => void) => {
                mockFocusListeners.add(listener);
                return () => {
                    mockFocusListeners.delete(listener);
                };
            },
            isVisible: () => true,
        },
        documentLanguage: { get: () => "", set: () => undefined },
        navigateHard: () => undefined,
        download: () => undefined,
        fetch: (input: RequestInfo | URL, init?: RequestInit) => globalThis.fetch(input, init),
        streamFetch: (input: RequestInfo | URL, init?: RequestInit) =>
            globalThis.fetch(input, init),
        imageUrls: { create: () => null, revoke: () => undefined },
        apiBase: "",
        authBase: "",
    }),
    emitFocus: () => {
        for (const listener of [...mockFocusListeners]) listener();
    },
    focusListenerCount: () => mockFocusListeners.size,
}));

jest.mock("../../../shell", () => ({
    useOrgEventsContext: () => mockOrgEvents,
}));

jest.mock("@console/api/inbox", () => {
    const actual = jest.requireActual("@console/api/inbox");
    return { ...actual, listConversations: jest.fn() };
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

import { act, renderHook, waitFor } from "@testing-library/react-native";
import type { OrgEvent } from "@console/api/events";
import { listConversations, type InboxConversation } from "@console/api/inbox";
import { FakeServer } from "@console/testing/server";
import { personalConversation } from "../list/testFixtures";
import {
    PERSONAL_CONVERSATIONS_LIMIT,
    PERSONAL_LIST_REFRESH_MS,
    triggersPersonalRefresh,
    usePersonalConversations,
} from "./usePersonalConversations";

const listMock = listConversations as jest.Mock;
const actualListConversations = jest.requireActual("@console/api/inbox")
    .listConversations as typeof listConversations;
const platformMock = jest.requireMock("@console/platform") as {
    emitFocus: () => void;
    focusListenerCount: () => number;
};

function deferred<T>() {
    let resolve: (value: T) => void = () => undefined;
    let reject: (reason?: unknown) => void = () => undefined;
    const promise = new Promise<T>((res, rej) => {
        resolve = res;
        reject = rej;
    });
    return { promise, resolve, reject };
}

function page(items: InboxConversation[]) {
    return { items, next_cursor: null };
}

function event(
    id: number,
    kind: string,
    conversationId: string | null,
    data: Record<string, unknown> = {},
): OrgEvent {
    return { id, kind, conversationId, data };
}

async function sleep(ms: number) {
    await act(async () => {
        await new Promise((resolve) => setTimeout(resolve, ms));
    });
}

beforeEach(() => {
    listMock.mockReset();
    listMock.mockResolvedValue(page([]));
    mockFocusListeners.clear();
    mockOrgEvents.events = [];
    mockOrgEvents.status = "open";
    mockOrgEvents.openGeneration = 1;
    mockOrgEvents.reconnect.mockReset();
    mockOrgEvents.resetInternalUnread.mockReset();
});

describe("usePersonalConversations", () => {
    it("sends exactly the four personal query parameters", async () => {
        listMock.mockImplementation(actualListConversations);
        const server = new FakeServer()
            .respond("GET", "/admin/v1/orgs/org_1/conversations?", {
                status: 200,
                body: page([]),
            })
            .install();
        const { result, unmount } = await renderHook(() => usePersonalConversations("org_1"));
        await waitFor(() => expect(result.current.loading).toBe(false));
        const calls = server.callsFor("GET", "/admin/v1/orgs/org_1/conversations");
        expect(calls).toHaveLength(1);
        const url = new URL(calls[0]?.url ?? "", "http://localhost");
        expect(url.pathname).toBe("/admin/v1/orgs/org_1/conversations");
        expect(Object.fromEntries(url.searchParams.entries())).toEqual({
            limit: "200",
            sort: "recent",
            line: "personal",
            line_owner: "me",
        });
        expect([...url.searchParams.keys()].sort()).toEqual([
            "limit",
            "line",
            "line_owner",
            "sort",
        ]);
        await unmount();
    });

    it("loads personal conversations with the desktop query and exposes rows", async () => {
        const first = personalConversation({ id: "p_1" });
        listMock.mockResolvedValue(page([first]));
        const { result } = await renderHook(() => usePersonalConversations("org_1"));
        expect(listMock).toHaveBeenCalledWith("org_1", {
            line: "personal",
            line_owner: "me",
            sort: "recent",
            limit: PERSONAL_CONVERSATIONS_LIMIT,
        });
        await waitFor(() => expect(result.current.loading).toBe(false));
        expect(result.current.conversations).toEqual([first]);
        expect(result.current.error).toBeNull();
    });

    it("clears rows immediately on org switch and discards the previous org response", async () => {
        const first = deferred<ReturnType<typeof page>>();
        const second = deferred<ReturnType<typeof page>>();
        listMock.mockImplementationOnce(() => first.promise);
        listMock.mockImplementationOnce(() => second.promise);
        const { result, rerender, unmount } = await renderHook(
            ({ orgId }: { orgId: string }) => usePersonalConversations(orgId),
            { initialProps: { orgId: "org_1" } },
        );
        expect(listMock).toHaveBeenCalledTimes(1);
        await rerender({ orgId: "org_2" });
        expect(listMock).toHaveBeenCalledTimes(2);
        expect(listMock).toHaveBeenLastCalledWith("org_2", {
            line: "personal",
            line_owner: "me",
            sort: "recent",
            limit: PERSONAL_CONVERSATIONS_LIMIT,
        });
        expect(result.current.conversations).toEqual([]);
        expect(result.current.loading).toBe(true);
        const stale = personalConversation({ id: "stale" });
        await act(async () => {
            first.resolve(page([stale]));
            await first.promise;
        });
        expect(result.current.conversations).toEqual([]);
        const fresh = personalConversation({ id: "fresh", org_id: "org_2" });
        await act(async () => {
            second.resolve(page([fresh]));
            await second.promise;
        });
        expect(result.current.conversations).toEqual([fresh]);
        expect(result.current.loading).toBe(false);
        await unmount();
    });

    it("clears loaded rows immediately when the org changes", async () => {
        const first = personalConversation({ id: "p_1" });
        listMock.mockResolvedValueOnce(page([first]));
        const second = deferred<ReturnType<typeof page>>();
        listMock.mockImplementationOnce(() => second.promise);
        const { result, rerender, unmount } = await renderHook(
            ({ orgId }: { orgId: string }) => usePersonalConversations(orgId),
            { initialProps: { orgId: "org_1" } },
        );
        await waitFor(() => expect(result.current.conversations).toEqual([first]));
        await rerender({ orgId: "org_2" });
        expect(result.current.conversations).toEqual([]);
        expect(result.current.loading).toBe(true);
        await act(async () => {
            second.resolve(page([]));
            await second.promise;
        });
        await unmount();
    });

    it("discards a stale response for the same org", async () => {
        const first = deferred<ReturnType<typeof page>>();
        const second = deferred<ReturnType<typeof page>>();
        listMock.mockImplementationOnce(() => first.promise);
        listMock.mockImplementationOnce(() => second.promise);
        const { result, unmount } = await renderHook(() => usePersonalConversations("org_1"));
        await act(() => result.current.reload());
        expect(listMock).toHaveBeenCalledTimes(2);
        const stale = personalConversation({ id: "stale" });
        await act(async () => {
            first.resolve(page([stale]));
            await first.promise;
        });
        expect(result.current.conversations).toEqual([]);
        const fresh = personalConversation({ id: "fresh" });
        await act(async () => {
            second.resolve(page([fresh]));
            await second.promise;
        });
        expect(result.current.conversations).toEqual([fresh]);
        await unmount();
    });

    it("coalesces a burst of events into one query after 200 ms", async () => {
        const first = personalConversation({ id: "p_1" });
        listMock.mockResolvedValueOnce(page([first]));
        const { result, rerender, unmount } = await renderHook(
            ({ orgId }: { orgId: string }) => usePersonalConversations(orgId),
            { initialProps: { orgId: "org_1" } },
        );
        await waitFor(() => expect(result.current.loading).toBe(false));
        expect(listMock).toHaveBeenCalledTimes(1);
        listMock.mockResolvedValueOnce(page([first]));
        mockOrgEvents.events = [
            event(10, "message.created", "p_new", { direction: "in", origin: "client" }),
            event(11, "read.updated", "p_1", { actor_id: "user:me" }),
            event(12, "conversation.updated", "p_1", {}),
        ];
        await rerender({ orgId: "org_1" });
        await sleep(100);
        expect(listMock).toHaveBeenCalledTimes(1);
        await sleep(PERSONAL_LIST_REFRESH_MS);
        expect(listMock).toHaveBeenCalledTimes(2);
        await unmount();
    });

    it("does not query for team events or for other kinds on unknown conversations", async () => {
        const first = personalConversation({ id: "p_1" });
        listMock.mockResolvedValue(page([first]));
        const { result, rerender, unmount } = await renderHook(
            ({ orgId }: { orgId: string }) => usePersonalConversations(orgId),
            { initialProps: { orgId: "org_1" } },
        );
        await waitFor(() => expect(result.current.loading).toBe(false));
        expect(listMock).toHaveBeenCalledTimes(1);
        mockOrgEvents.events = [
            event(20, "message.created", "int_conv", { channel: "internal" }),
            event(21, "conversation.updated", "int_conv", { channel: "internal" }),
            event(22, "read.updated", "unknown_personal", {}),
            event(23, "message.updated", "unknown_personal", {}),
        ];
        await rerender({ orgId: "org_1" });
        await sleep(PERSONAL_LIST_REFRESH_MS + 100);
        expect(listMock).toHaveBeenCalledTimes(1);
        expect(triggersPersonalRefresh(mockOrgEvents.events[0] as OrgEvent, new Set(["int_conv"]))).toBe(false);
        expect(triggersPersonalRefresh(mockOrgEvents.events[2] as OrgEvent, new Set(["p_1"]))).toBe(false);
        expect(triggersPersonalRefresh(mockOrgEvents.events[1] as OrgEvent, new Set(["int_conv"]))).toBe(false);
        expect(triggersPersonalRefresh(mockOrgEvents.events[3] as OrgEvent, new Set(["p_1"]))).toBe(false);
        expect(triggersPersonalRefresh(event(25, "message.created", "unknown", {}), new Set())).toBe(true);
        await unmount();
    });

    it("refreshes when a personal conversation is created on a company line", async () => {
        const first = personalConversation({ id: "p_1" });
        listMock.mockResolvedValue(page([first]));
        const { result, rerender, unmount } = await renderHook(() => usePersonalConversations("org_1"));
        await waitFor(() => expect(result.current.loading).toBe(false));
        expect(triggersPersonalRefresh(event(60, "conversation.updated", "p_new", {}), new Set(["p_1"]))).toBe(true);
        expect(triggersPersonalRefresh(event(61, "assignment.changed", "p_new", {}), new Set(["p_1"]))).toBe(true);
        mockOrgEvents.events = [event(60, "conversation.updated", "p_new", {})];
        await rerender({ orgId: "org_1" });
        await sleep(PERSONAL_LIST_REFRESH_MS + 100);
        expect(listMock).toHaveBeenCalledTimes(2);
        await unmount();
    });

    it("refreshes for listed personal conversation events and client messages", async () => {
        const first = personalConversation({ id: "p_1" });
        listMock.mockResolvedValue(page([first]));
        const { result, rerender, unmount } = await renderHook(
            ({ orgId }: { orgId: string }) => usePersonalConversations(orgId),
            { initialProps: { orgId: "org_1" } },
        );
        await waitFor(() => expect(result.current.loading).toBe(false));
        mockOrgEvents.events = [event(30, "read.updated", "p_1", { actor_id: "user:me" })];
        await rerender({ orgId: "org_1" });
        await sleep(PERSONAL_LIST_REFRESH_MS + 100);
        expect(listMock).toHaveBeenCalledTimes(2);
        mockOrgEvents.events = [
            event(30, "read.updated", "p_1", { actor_id: "user:me" }),
            event(31, "message.created", "p_unknown", { direction: "in", origin: "client" }),
        ];
        await rerender({ orgId: "org_1" });
        await sleep(PERSONAL_LIST_REFRESH_MS + 100);
        expect(listMock).toHaveBeenCalledTimes(3);
        mockOrgEvents.events = [
            event(30, "read.updated", "p_1", { actor_id: "user:me" }),
            event(31, "message.created", "p_unknown", { direction: "in", origin: "client" }),
            event(32, "assignment.changed", "p_1", {}),
        ];
        await rerender({ orgId: "org_1" });
        await sleep(PERSONAL_LIST_REFRESH_MS + 100);
        expect(listMock).toHaveBeenCalledTimes(4);
        await unmount();
    });

    it("refreshes on reconnect and on app foreground", async () => {
        const first = personalConversation({ id: "p_1" });
        listMock.mockResolvedValue(page([first]));
        const { result, rerender, unmount } = await renderHook(
            ({ orgId }: { orgId: string }) => usePersonalConversations(orgId),
            { initialProps: { orgId: "org_1" } },
        );
        await waitFor(() => expect(result.current.loading).toBe(false));
        expect(platformMock.focusListenerCount()).toBe(1);
        mockOrgEvents.openGeneration = 2;
        await rerender({ orgId: "org_1" });
        await sleep(PERSONAL_LIST_REFRESH_MS + 100);
        expect(listMock).toHaveBeenCalledTimes(2);
        await act(async () => {
            platformMock.emitFocus();
        });
        await sleep(PERSONAL_LIST_REFRESH_MS + 100);
        expect(listMock).toHaveBeenCalledTimes(3);
        await unmount();
        expect(platformMock.focusListenerCount()).toBe(0);
    });

    it("keeps existing rows after a silent refresh failure and exposes initial failures", async () => {
        const first = personalConversation({ id: "p_1" });
        listMock.mockResolvedValueOnce(page([first]));
        const { result, rerender, unmount } = await renderHook(
            ({ orgId }: { orgId: string }) => usePersonalConversations(orgId),
            { initialProps: { orgId: "org_1" } },
        );
        await waitFor(() => expect(result.current.conversations).toEqual([first]));
        listMock.mockRejectedValueOnce(new Error("offline"));
        mockOrgEvents.events = [event(40, "message.created", "p_1", { direction: "in" })];
        await rerender({ orgId: "org_1" });
        await sleep(PERSONAL_LIST_REFRESH_MS + 100);
        expect(result.current.conversations).toEqual([first]);
        expect(result.current.error).toBeInstanceOf(Error);
        expect(result.current.loading).toBe(false);
        await unmount();

        listMock.mockReset();
        listMock.mockRejectedValueOnce(new Error("offline"));
        const failed = await renderHook(() => usePersonalConversations("org_1"));
        await waitFor(() => expect(failed.result.current.loading).toBe(false));
        expect(failed.result.current.conversations).toEqual([]);
        expect(failed.result.current.error).toBeInstanceOf(Error);
        const recovered = personalConversation({ id: "p_2" });
        listMock.mockResolvedValueOnce(page([recovered]));
        await act(() => failed.result.current.reload());
        await waitFor(() => expect(failed.result.current.conversations).toEqual([recovered]));
        expect(failed.result.current.error).toBeNull();
        await failed.unmount();
    });

    it("cancels a pending burst wait on unmount", async () => {
        const first = personalConversation({ id: "p_1" });
        listMock.mockResolvedValueOnce(page([first]));
        const { result, rerender, unmount } = await renderHook(
            ({ orgId }: { orgId: string }) => usePersonalConversations(orgId),
            { initialProps: { orgId: "org_1" } },
        );
        await waitFor(() => expect(result.current.loading).toBe(false));
        listMock.mockClear();
        mockOrgEvents.events = [event(50, "message.created", "p_2", { direction: "in" })];
        await rerender({ orgId: "org_1" });
        await unmount();
        await sleep(PERSONAL_LIST_REFRESH_MS + 100);
        expect(listMock).not.toHaveBeenCalled();
    });
});
