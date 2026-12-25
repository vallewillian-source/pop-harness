import { act, renderHook, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { ContactItem, ContactsList } from "../api/contacts";
import {
    useContactList,
    type ContactListFetcher,
    type ContactChangeEventLike,
} from "./useContactList";

function contact(id: string, name: string): ContactItem {
    return {
        id,
        name,
        letter: name.charAt(0).toUpperCase(),
        phone: "5511900000000",
        avatar_version: null,
        origins: [{ integration_id: "int_1", label: "Store", kind: "whatsapp" }],
        last_contact_at: 1700000000000,
    };
}

function pageOf(items: ContactItem[], total: number): ContactsList {
    return {
        items,
        total,
        letters: [{ letter: "A", count: total, offset: 0 }],
        sync: null,
    } as ContactsList;
}

function deferred<T>() {
    let resolve: (value: T) => void = () => undefined;
    let reject: (reason?: unknown) => void = () => undefined;
    const promise = new Promise<T>((resolvePromise, rejectPromise) => {
        resolve = resolvePromise;
        reject = rejectPromise;
    });
    return { promise, resolve, reject };
}

describe("useContactList", () => {
    it("loads the first page of 100 and exposes letters and total", async () => {
        const fetcher: ContactListFetcher = vi.fn(async (params) => {
            expect(params.limit).toBe(100);
            expect(params.offset).toBe(0);
            return pageOf([contact("ct_1", "Alice Novak")], 1);
        });
        const { result } = renderHook(() => useContactList("org_1", { fetcher }));
        await waitFor(() => expect(result.current.status).toBe("ready"));
        expect(result.current.items[0]?.name).toBe("Alice Novak");
        expect(result.current.total).toBe(1);
        expect(result.current.letters).toEqual([{ letter: "A", count: 1, offset: 0 }]);
        expect(result.current.loadedOffsets).toEqual([0]);
    });

    it("waits 250 ms after typing and cancels the previous search", async () => {
        const calls: string[] = [];
        const fetcher: ContactListFetcher = async (params) => {
            calls.push(params.q);
            return pageOf([contact("ct_1", `Name ${params.q}`)], 1);
        };
        const { result, rerender } = renderHook(
            ({ query }: { query: string }) => useContactList("org_1", { fetcher, query }),
            { initialProps: { query: "" } },
        );
        await waitFor(() => expect(result.current.status).toBe("ready"));
        expect(calls).toEqual([""]);

        rerender({ query: "ali" });
        expect(calls).toEqual([""]);
        await waitFor(() => expect(result.current.query).toBe("ali"), { timeout: 2_000 });
        expect(calls).toEqual(["", "ali"]);
        expect(result.current.items[0]?.name).toBe("Name ali");
    });

    it("ignores a late response from a superseded search", async () => {
        const stale = deferred<ContactsList>();
        const fetcher: ContactListFetcher = vi.fn((params) =>
            params.q === "velho"
                ? stale.promise
                : Promise.resolve(pageOf([contact("ct_2", "New Name")], 1)),
        );
        const { result, rerender } = renderHook(
            ({ query }: { query: string }) => useContactList("org_1", { fetcher, query, debounceMs: 0 }),
            { initialProps: { query: "velho" } },
        );
        rerender({ query: "novo" });
        await waitFor(() => expect(result.current.items[0]?.name).toBe("New Name"));

        await act(async () => {
            stale.resolve(pageOf([contact("ct_1", "Old Name")], 1));
        });
        expect(result.current.items[0]?.name).toBe("New Name");
    });

    it("loads more pages on demand and keeps them by offset when responses arrive out of order", async () => {
        const pending = new Map<number, ReturnType<typeof deferred<ContactsList>>>();
        const fetcher: ContactListFetcher = (params) => {
            if (params.offset === 0) {
                return Promise.resolve(pageOf([contact("ct_0", "First")], 250));
            }
            const box = deferred<ContactsList>();
            pending.set(params.offset, box);
            return box.promise;
        };
        const { result } = renderHook(() => useContactList("org_1", { fetcher, pageSize: 100 }));
        await waitFor(() => expect(result.current.status).toBe("ready"));

        act(() => {
            result.current.ensureRange(0, 250);
        });
        await act(async () => {
            pending.get(200)?.resolve(pageOf([contact("ct_200", "Last")], 250));
        });
        expect(result.current.items[200]?.name).toBe("Last");
        expect(result.current.items[100]).toBeNull();

        await act(async () => {
            pending.get(100)?.resolve(pageOf([contact("ct_100", "Middle")], 250));
        });
        expect(result.current.items[100]?.name).toBe("Middle");
        expect(result.current.loadedOffsets).toEqual([0, 100, 200]);
    });

    it("reloads on contacts.changed without losing the loaded position", async () => {
        let total = 250;
        let renamed = false;
        const fetcher: ContactListFetcher = async (params) => {
            if (!renamed) return pageOf([contact(`ct_${params.offset}`, `Name ${params.offset}`)], total);
            return pageOf([contact(`ct_${params.offset}`, `New ${params.offset}`)], total);
        };
        const event: ContactChangeEventLike = {
            id: 7,
            kind: "contacts.changed",
            data: { scope: "channel", integration_id: "int_1" },
        };
        const { result, rerender } = renderHook(
            ({ events }: { events: ContactChangeEventLike[] }) =>
                useContactList("org_1", { fetcher, integrationId: "int_1", events }),
            { initialProps: { events: [] as ContactChangeEventLike[] } },
        );
        await waitFor(() => expect(result.current.status).toBe("ready"));
        act(() => {
            result.current.ensureRange(100, 101);
        });
        await waitFor(() => expect(result.current.loadedOffsets).toEqual([0, 100]));

        renamed = true;
        total = 120;
        rerender({ events: [event] });
        await waitFor(() => expect(result.current.items[100]?.name).toBe("New 100"));
        expect(result.current.total).toBe(120);
        expect(result.current.loadedOffsets).toEqual([0, 100]);
        expect(result.current.items[119]).toBeNull();
        expect(result.current.items.length).toBe(120);
    });

    it("ignores contacts.changed for another channel", async () => {
        const fetcher: ContactListFetcher = vi.fn(async () => pageOf([contact("ct_1", "Alice Novak")], 1));
        const { result, rerender } = renderHook(
            ({ events }: { events: ContactChangeEventLike[] }) =>
                useContactList("org_1", { fetcher, integrationId: "int_1", events }),
            { initialProps: { events: [] as ContactChangeEventLike[] } },
        );
        await waitFor(() => expect(result.current.status).toBe("ready"));
        expect(fetcher).toHaveBeenCalledTimes(1);

        rerender({
            events: [{ id: 3, kind: "contacts.changed", data: { scope: "channel", integration_id: "int_2" } }],
        });
        await act(async () => {
            await Promise.resolve();
        });
        expect(fetcher).toHaveBeenCalledTimes(1);
    });

    it("shrinks the items when the list changes during scrolling", async () => {
        let total = 300;
        const fetcher: ContactListFetcher = async (params) =>
            pageOf([contact(`ct_${params.offset}`, `Name ${params.offset}`)], total);
        const { result } = renderHook(() => useContactList("org_1", { fetcher }));
        await waitFor(() => expect(result.current.status).toBe("ready"));
        act(() => {
            result.current.ensureRange(200, 201);
        });
        await waitFor(() => expect(result.current.loadedOffsets).toEqual([0, 200]));

        total = 150;
        act(() => {
            result.current.reload();
        });
        await waitFor(() => expect(result.current.total).toBe(150));
        expect(result.current.loadedOffsets).toEqual([0]);
        expect(result.current.items.length).toBe(150);
        expect(result.current.items[200]).toBeUndefined();
    });

    it("reports an error when the first page fails and recovers on reload", async () => {
        let fail = true;
        const fetcher: ContactListFetcher = async () =>
            fail ? Promise.reject(new Error("offline")) : pageOf([contact("ct_1", "Alice Novak")], 1);
        const { result } = renderHook(() => useContactList("org_1", { fetcher }));
        await waitFor(() => expect(result.current.status).toBe("error"));

        fail = false;
        act(() => {
            result.current.reload();
        });
        await waitFor(() => expect(result.current.status).toBe("ready"));
        expect(result.current.items[0]?.name).toBe("Alice Novak");
    });

    it("does not fetch while disabled or without an org", async () => {
        const fetcher: ContactListFetcher = vi.fn(async () => pageOf([], 0));
        const disabled = renderHook(() => useContactList("org_1", { fetcher, enabled: false }));
        const noOrg = renderHook(() => useContactList("", { fetcher }));
        expect(disabled.result.current.status).toBe("idle");
        expect(noOrg.result.current.status).toBe("idle");
        expect(fetcher).not.toHaveBeenCalled();
    });
});
