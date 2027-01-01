import { act, renderHook, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ApiError } from "../api/client";
import type {
    ActiveContactCheckBody,
    ActiveContactCheckResult,
    ActiveContactExisting,
    ActiveContactOpenBody,
    ActiveContactTargets,
    ActiveContactSection,
} from "../api/activeContact";
import type { InternalConversation } from "../api/internalChat";
import {
    useActiveContact,
    type ActiveContactClient,
    type UseActiveContactOptions,
} from "./useActiveContact";

function deferred<T>() {
    let resolve: (value: T) => void = () => undefined;
    let reject: (reason?: unknown) => void = () => undefined;
    const promise = new Promise<T>((resolvePromise, rejectPromise) => {
        resolve = resolvePromise;
        reject = rejectPromise;
    });
    return { promise, resolve, reject };
}

function preview(overrides: Partial<ActiveContactCheckResult> = {}): ActiveContactCheckResult {
    return {
        contact: { name: null, phone: "+5511900000000", avatar_url: null },
        channels: [
            {
                integration_id: "int_1",
                label: "Company line",
                personal_line: false,
                selected: true,
            },
        ],
        existing: null,
        assistant: null,
        suggested: "create",
        ...overrides,
    };
}

function existingConversation(overrides: Partial<ActiveContactExisting> = {}): ActiveContactExisting {
    return {
        conversation_id: "conv_1",
        scope: "company",
        version: 7,
        status: "transferred",
        department: { id: "dep_1", name: "Sales" },
        attended_by: { kind: "human", name: "Bruno" },
        ...overrides,
    };
}

function internalConversation(id: string): InternalConversation {
    return { id } as InternalConversation;
}

function makeClient(overrides: Partial<ActiveContactClient> = {}): ActiveContactClient {
    return {
        listTargets: vi.fn(async () => ({ sections: [] })),
        check: vi.fn(async () => preview()),
        open: vi.fn(async () => ({
            conversation_id: "conv_new",
            outcome: "created",
            personal: true,
        })),
        openInternal: vi.fn(async () => internalConversation("conv_internal")),
        ...overrides,
    };
}

function renderActiveContact(
    client: ActiveContactClient,
    options: Omit<UseActiveContactOptions, "client"> = {},
) {
    return renderHook(() =>
        useActiveContact("org_1", { enabled: false, client, ...options }),
    );
}

describe("useActiveContact phone typing", () => {
    it("never checks WhatsApp while the person types the number", async () => {
        const client = makeClient();
        const { result } = renderActiveContact(client);

        await act(async () => {
            await result.current.selectNewNumber();
        });
        for (const digit of "11912345678") {
            const text = `${result.current.phoneText}${digit}`;
            act(() => {
                result.current.editPhone({ text, caret: text.length });
            });
        }

        expect(result.current.phoneText).toBe("(11) 91234-5678");
        expect(result.current.phoneE164).toBe("+5511912345678");
        await new Promise((resolve) => setTimeout(resolve, 20));
        expect(client.check).not.toHaveBeenCalled();
        expect(client.open).not.toHaveBeenCalled();
        expect(result.current.checkStatus).toBe("idle");
    });

    it("masks a pasted number and changes the country from the pasted code", () => {
        const client = makeClient();
        const { result } = renderActiveContact(client);

        act(() => {
            result.current.selectNewNumber();
        });
        act(() => {
            result.current.editPhone({ text: "+1 (415) 555-0100", caret: 17 });
        });

        expect(result.current.phoneCountry.iso2).toBe("US");
        expect(result.current.phoneText).toBe("(415) 555-0100");
        expect(result.current.phoneE164).toBe("+14155550100");
    });

    it("refuses to submit an incomplete number without calling the server", async () => {
        const client = makeClient();
        const { result } = renderActiveContact(client);

        act(() => {
            result.current.selectNewNumber();
        });
        act(() => {
            result.current.editPhone({ text: "119", caret: 3 });
        });
        let outcome: unknown;
        await act(async () => {
            outcome = await result.current.submit();
        });

        expect(outcome).toBeNull();
        expect(client.check).not.toHaveBeenCalled();
        expect(client.open).not.toHaveBeenCalled();
        expect(result.current.checkStatus).toBe("error");
        expect(result.current.error?.titleKey).toBe("activeContact.errorIncomplete");
        expect(result.current.error?.field).toBe("phone");
    });
});

describe("useActiveContact check races", () => {
    it("discards a delayed check response from a previous target", async () => {
        const oldCheck = deferred<ActiveContactCheckResult>();
        const newCheck = deferred<ActiveContactCheckResult>();
        const check = vi.fn((_org: string, body: ActiveContactCheckBody) => {
            if (body.target.kind === "contact" && body.target.id === "ct_old") return oldCheck.promise;
            return newCheck.promise;
        });
        const client = makeClient({ check });
        const { result } = renderActiveContact(client);

        let oldSelection: Promise<ActiveContactCheckResult | null> = Promise.resolve(null);
        let newSelection: Promise<ActiveContactCheckResult | null> = Promise.resolve(null);
        act(() => {
            oldSelection = result.current.selectTarget({ kind: "contact", id: "ct_old", name: "Old" });
        });
        expect(result.current.checkStatus).toBe("checking");

        act(() => {
            newSelection = result.current.selectTarget({ kind: "contact", id: "ct_new", name: "New" });
        });
        await act(async () => {
            newCheck.resolve(
                preview({
                    contact: { name: "New", phone: null, avatar_url: null },
                }),
            );
            await newSelection;
        });
        expect(result.current.checkResult?.contact.name).toBe("New");

        await act(async () => {
            oldCheck.resolve(
                preview({
                    contact: { name: "Old", phone: null, avatar_url: null },
                }),
            );
            await oldSelection;
        });

        expect(result.current.target).toMatchObject({ kind: "contact", name: "New" });
        expect(result.current.checkResult?.contact.name).toBe("New");
        expect(result.current.state.check).toMatchObject({ status: "ready" });
    });

    it("invalidates the check when the number changes and drops its late response", async () => {
        const pending = deferred<ActiveContactCheckResult>();
        const client = makeClient({ check: vi.fn(() => pending.promise) });
        const { result } = renderActiveContact(client);

        act(() => {
            result.current.selectNewNumber();
        });
        act(() => {
            result.current.editPhone({ text: "11912345678", caret: 11 });
        });
        let checking: Promise<ActiveContactCheckResult | null> = Promise.resolve(null);
        act(() => {
            checking = result.current.requestCheck();
        });
        expect(client.check).toHaveBeenCalledTimes(1);

        act(() => {
            result.current.editPhone({ text: "11912345679", caret: 11 });
        });
        await act(async () => {
            pending.resolve(preview({ existing: existingConversation() }));
            await checking;
        });

        expect(result.current.checkStatus).toBe("idle");
        expect(result.current.checkResult).toBeNull();
        expect(result.current.existing).toBeNull();
        expect(result.current.error).toBeNull();
    });

    it("maps a server check rejection to its localized error", async () => {
        const client = makeClient({
            check: vi.fn(async () => {
                throw new ApiError(409, "not_on_channel", "not on WhatsApp");
            }),
        });
        const { result } = renderActiveContact(client);

        await act(async () => {
            await result.current.selectTarget({ kind: "contact", id: "ct_1", name: "Alice" });
        });

        expect(result.current.checkStatus).toBe("error");
        expect(result.current.error?.code).toBe("not_on_channel");
        expect(result.current.error?.titleKey).toBe("activeContact.errorNotOnWhatsApp");
        expect(result.current.error?.field).toBe("phone");
    });
});

describe("useActiveContact submit flow", () => {
    it("checks a new number and opens the conversation in one click when nothing exists", async () => {
        const client = makeClient();
        const { result } = renderActiveContact(client);

        act(() => {
            result.current.selectNewNumber();
        });
        act(() => {
            result.current.editPhone({ text: "11912345678", caret: 11 });
        });
        let outcome: unknown;
        await act(async () => {
            outcome = await result.current.submit();
        });

        expect(client.check).toHaveBeenCalledTimes(1);
        expect(client.check).toHaveBeenCalledWith(
            "org_1",
            {
                target: { kind: "phone", phone: "+5511912345678" },
                integration_id: null,
                destination: { kind: "personal" },
            },
            expect.objectContaining({ signal: expect.any(AbortSignal) }),
        );
        expect(client.open).toHaveBeenCalledTimes(1);
        expect(client.open).toHaveBeenCalledWith(
            "org_1",
            {
                target: { kind: "phone", phone: "+5511912345678" },
                integration_id: "int_1",
                destination: { kind: "personal" },
                existing: "reopen",
                with_assistant: false,
            },
        );
        expect(outcome).toEqual({
            kind: "conversation",
            conversationId: "conv_new",
            outcome: "created",
            personal: true,
        });
        expect(result.current.opened).toEqual(outcome);
    });

    it("stops at the existing conversation preview before opening", async () => {
        const client = makeClient({
            check: vi.fn(async () =>
                preview({ existing: existingConversation(), suggested: "reopen" }),
            ),
        });
        const { result } = renderActiveContact(client);

        act(() => {
            result.current.selectNewNumber();
        });
        act(() => {
            result.current.editPhone({ text: "11912345678", caret: 11 });
        });
        let first: unknown;
        await act(async () => {
            first = await result.current.submit();
        });

        expect(first).toBeNull();
        expect(client.check).toHaveBeenCalledTimes(1);
        expect(client.open).not.toHaveBeenCalled();
        expect(result.current.existing?.version).toBe(7);

        let second: unknown;
        await act(async () => {
            second = await result.current.submit();
        });

        expect(second).toMatchObject({ kind: "conversation", conversationId: "conv_new" });
        expect(client.open).toHaveBeenCalledTimes(1);
        expect(client.open).toHaveBeenCalledWith(
            "org_1",
            expect.objectContaining({ existing: "reopen", expected_version: 7 }),
        );
    });

    it("refreshes the card and retries with the new version after a conflict", async () => {
        const changed = existingConversation({ version: 9, status: "transferred" });
        const open = vi.fn()
            .mockRejectedValueOnce(
                new ApiError(409, "conversation_changed", "changed", { existing: changed }),
            )
            .mockResolvedValueOnce({
                conversation_id: "conv_1",
                outcome: "taken_over",
                personal: false,
            });
        const client = makeClient({
            open,
            check: vi.fn(async () =>
                preview({ existing: existingConversation(), suggested: "reopen" }),
            ),
        });
        const { result } = renderActiveContact(client);

        await act(async () => {
            await result.current.selectTarget({ kind: "contact", id: "ct_1", name: "Alice" });
        });
        expect(result.current.existing?.version).toBe(7);

        let first: unknown;
        await act(async () => {
            first = await result.current.submit();
        });

        expect(first).toBeNull();
        expect(result.current.changed).toBe(true);
        expect(result.current.existing?.version).toBe(9);
        expect(result.current.error?.code).toBe("conversation_changed");
        expect(result.current.error?.titleKey).toBe("activeContact.existingChangedTitle");

        let second: unknown;
        await act(async () => {
            second = await result.current.submit();
        });

        expect(second).toMatchObject({ kind: "conversation", outcome: "taken_over" });
        expect(open).toHaveBeenCalledTimes(2);
        expect((open.mock.calls[0]?.[1] as ActiveContactOpenBody).expected_version).toBe(7);
        expect((open.mock.calls[1]?.[1] as ActiveContactOpenBody).expected_version).toBe(9);
    });

    it("opens a colleague through the existing internal chat route", async () => {
        const client = makeClient();
        const { result } = renderActiveContact(client);

        await act(async () => {
            await result.current.selectColleague({ actorId: "user:2", name: "Bruno" });
        });
        expect(client.check).not.toHaveBeenCalled();

        let outcome: unknown;
        await act(async () => {
            outcome = await result.current.submit();
        });

        expect(outcome).toEqual({ kind: "internal", conversationId: "conv_internal" });
        expect(client.openInternal).toHaveBeenCalledWith("org_1", { participant_ids: ["user:2"] });
        expect(client.check).not.toHaveBeenCalled();
        expect(client.open).not.toHaveBeenCalled();
    });

    it("submits only once while an open request is in flight", async () => {
        const pending = deferred<{
            conversation_id: string;
            outcome: string;
            personal: boolean;
        }>();
        const open = vi.fn(() => pending.promise);
        const client = makeClient({ open: open as unknown as ActiveContactClient["open"] });
        const { result } = renderActiveContact(client);

        await act(async () => {
            await result.current.selectTarget({ kind: "contact", id: "ct_1", name: "Alice" });
        });
        let first: Promise<unknown> = Promise.resolve(null);
        let second: Promise<unknown> = Promise.resolve(null);
        await act(async () => {
            first = result.current.submit();
            second = result.current.submit();
            expect(await second).toBeNull();
            pending.resolve({ conversation_id: "conv_new", outcome: "created", personal: true });
            expect(await first).toMatchObject({ kind: "conversation" });
        });

        expect(open).toHaveBeenCalledTimes(1);
    });

    it("uses the chosen department and assistant when opening", async () => {
        const client = makeClient({
            check: vi.fn(async () =>
                preview({ assistant: { agent_id: "agt_1", name: "Assistant" } }),
            ),
        });
        const { result } = renderActiveContact(client);

        act(() => {
            result.current.selectNewNumber();
        });
        act(() => {
            result.current.setDestination({
                kind: "department",
                departmentId: "dep_1",
                departmentName: "Sales",
            });
            result.current.setWithAssistant(true);
        });
        act(() => {
            result.current.editPhone({ text: "11912345678", caret: 11 });
        });
        await act(async () => {
            await result.current.submit();
        });

        expect(client.check).toHaveBeenCalledWith(
            "org_1",
            expect.objectContaining({
                destination: { kind: "department", department_id: "dep_1" },
            }),
            expect.anything(),
        );
        expect(client.open).toHaveBeenCalledWith(
            "org_1",
            expect.objectContaining({
                destination: { kind: "department", department_id: "dep_1" },
                with_assistant: true,
            }),
        );
    });
});

describe("useActiveContact picker search", () => {
    function section(source: string, names: string[], cursor: string | null = null): ActiveContactSection {
        return {
            source,
            label: source,
            items: names.map((name, index) => ({
                target: { kind: "contact", id: `${source}_${index}_${name}` },
                name,
                phone: null,
                avatar_url: null,
                origins: [],
            })),
            next_cursor: cursor,
        };
    }

    it("discards a late response for an older query", async () => {
        const pending = new Map<string, ReturnType<typeof deferred<ActiveContactTargets>>>();
        const listTargets = vi.fn((_org: string, params: { q?: string }) => {
            const box = deferred<ActiveContactTargets>();
            pending.set(params.q ?? "", box);
            return box.promise;
        });
        const client = makeClient({
            listTargets: listTargets as unknown as ActiveContactClient["listTargets"],
        });
        const { result } = renderHook(() =>
            useActiveContact("org_1", { debounceMs: 0, client }),
        );
        await waitFor(() => expect(pending.has("")).toBe(true));
        await act(async () => {
            pending.get("")?.resolve({ sections: [section("org", ["Start"])] });
        });
        await waitFor(() => expect(result.current.searchStatus).toBe("ready"));

        act(() => {
            result.current.setQuery("old");
        });
        await waitFor(() => expect(pending.has("old")).toBe(true));
        act(() => {
            result.current.setQuery("new");
        });
        await waitFor(() => expect(pending.has("new")).toBe(true));

        await act(async () => {
            pending.get("new")?.resolve({ sections: [section("org", ["New"])] });
        });
        await waitFor(() => expect(result.current.sections[0]?.items[0]?.name).toBe("New"));
        await act(async () => {
            pending.get("old")?.resolve({ sections: [section("org", ["Old"])] });
        });

        expect(result.current.query).toBe("new");
        expect(result.current.sections[0]?.items[0]?.name).toBe("New");
    });

    it("loads the next page of a section and exposes hasMore", async () => {
        const listTargets = vi.fn()
            .mockResolvedValueOnce({ sections: [section("org", ["Alice"], "cursor_1")] as ActiveContactSection[] })
            .mockResolvedValueOnce({
                sections: [section("org", ["Alice", "Ana"], null)] as ActiveContactSection[],
            });
        const client = makeClient({
            listTargets: listTargets as unknown as ActiveContactClient["listTargets"],
        });
        const { result } = renderHook(() =>
            useActiveContact("org_1", { debounceMs: 0, client }),
        );
        await waitFor(() => expect(result.current.searchStatus).toBe("ready"));
        expect(result.current.hasMore).toBe(true);

        act(() => {
            result.current.loadMore();
        });
        await waitFor(() =>
            expect(result.current.sections[0]?.items.map((entry) => entry.name)).toEqual([
                "Alice",
                "Ana",
            ]),
        );

        expect(listTargets).toHaveBeenLastCalledWith(
            "org_1",
            expect.objectContaining({ source: "org", cursor: "cursor_1" }),
        );
        expect(result.current.hasMore).toBe(false);
    });

    it("retries the current query", async () => {
        const listTargets = vi.fn(async () => ({ sections: [section("org", ["Alice"])] }));
        const client = makeClient({
            listTargets: listTargets as unknown as ActiveContactClient["listTargets"],
        });
        const { result } = renderHook(() =>
            useActiveContact("org_1", { debounceMs: 0, client }),
        );
        await waitFor(() => expect(result.current.searchStatus).toBe("ready"));
        const initialCalls = listTargets.mock.calls.length;

        act(() => {
            result.current.retrySearch();
        });
        await waitFor(() => expect(listTargets.mock.calls.length).toBe(initialCalls + 1));
    });

    it("resets the form and searches again", async () => {
        const listTargets = vi.fn(async () => ({ sections: [] }));
        const client = makeClient({
            listTargets: listTargets as unknown as ActiveContactClient["listTargets"],
        });
        const { result } = renderHook(() =>
            useActiveContact("org_1", { debounceMs: 0, client, country: undefined }),
        );
        await waitFor(() => expect(result.current.searchStatus).toBe("ready"));
        act(() => {
            result.current.selectNewNumber();
        });
        act(() => {
            result.current.editPhone({ text: "11912345678", caret: 11 });
        });
        const callsBeforeReset = listTargets.mock.calls.length;

        act(() => {
            result.current.reset();
        });

        expect(result.current.target).toBeNull();
        expect(result.current.phoneText).toBe("");
        await waitFor(() => expect(listTargets.mock.calls.length).toBe(callsBeforeReset + 1));
    });
});
