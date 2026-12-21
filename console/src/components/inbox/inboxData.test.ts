import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, renderHook, waitFor } from "@testing-library/react";
import type { InboxConversation, InboxPage, InboxQuery } from "../../api/inbox";
import { clearPeopleCache } from "../../hooks/usePeople";
import { FakeServer } from "../../testing/server";
import { listStructure } from "../../api/structure";

const api = vi.hoisted(() => ({
    listConversations: vi.fn(),
    loadDepartmentCounts: vi.fn(),
    markConversationRead: vi.fn(),
}));

vi.mock("../../api/inbox", () => ({
    listConversations: (...args: unknown[]) => api.listConversations(...args),
    loadDepartmentCounts: (...args: unknown[]) => api.loadDepartmentCounts(...args),
    markConversationRead: (...args: unknown[]) => api.markConversationRead(...args),
}));

const integrationApi = vi.hoisted(() => ({
    listOrgIntegrations: vi.fn(),
}));

vi.mock("../../api/integrations", async (importOriginal) => {
    const actual = await importOriginal<typeof import("../../api/integrations")>();
    return {
        ...actual,
        listOrgIntegrations: (...args: unknown[]) => integrationApi.listOrgIntegrations(...args),
    };
});

vi.mock("../../api/structure", () => ({
    listStructure: vi.fn(async () => []),
}));

import {
    EMPTY_INBOX_FILTERS,
    applyInboxEvent,
    buildInboxQuery,
    conversationName,
    hasMultipleWhatsappNumbers,
    inboxCounts,
    memberLineOwner,
    memberLineOwnerId,
    partitionInbox,
    useInboxConversations,
    useInboxDepartments,
    useInboxWhatsappNumbers,
    useMemberLineOwner,
    viaNumberFor,
    whatsappNumberMap,
    type InboxFilters,
    type InboxListState,
} from "./inboxData";

function conversation(id: string, unread = 0): InboxConversation {
    return {
        id,
        org_id: "org_1",
        agent_id: "agent_1",
        channel: "whatsapp",
        status: "open",
        external_peer: id,
        summary: null,
        target_department_id: null,
        assignee_id: null,
        version: 1,
        created_at: 1,
        updated_at: 2,
        last_message_at: 2,
        unread,
    };
}

function page(items: InboxConversation[], unread: number): InboxPage {
    return {
        items,
        next_cursor: null,
        counts: { all: items.length, queue: 0, mine: 0, ai: 0, unread, closed: 0 },
    };
}

beforeEach(() => {
    api.listConversations.mockReset();
    api.loadDepartmentCounts.mockReset();
    clearPeopleCache();
});

afterEach(() => {
    clearPeopleCache();
    vi.unstubAllGlobals();
});

describe("member line owner", () => {
    const memberLine = {
        ...conversation("conv_member"),
        agent_id: null,
        channel_owner_actor_id: "user:alice",
    };

    it("recognizes a member line only when there is no assistant and an owner id", () => {
        expect(memberLineOwnerId(memberLine)).toBe("user:alice");
        expect(memberLineOwnerId({ ...memberLine, channel_owner_actor_id: "  " })).toBeNull();
        expect(memberLineOwnerId({ ...memberLine, channel_owner_actor_id: null })).toBeNull();
        expect(memberLineOwnerId(conversation("conv_agent"))).toBeNull();
        expect(
            memberLineOwnerId({ ...conversation("conv_ownerless"), agent_id: null }),
        ).toBeNull();
        expect(
            memberLineOwnerId({
                ...conversation("conv_agent_owner"),
                channel_owner_actor_id: "user:alice",
            }),
        ).toBeNull();
    });

    it("resolves the owner name from the people list and falls back to the actor id", () => {
        expect(
            memberLineOwner(memberLine, [
                { actorId: "user:alice", name: "  Alice Prado  " },
            ]),
        ).toEqual({ actorId: "user:alice", name: "Alice Prado" });
        expect(memberLineOwner(memberLine, [{ actorId: "alice", name: "Alice Prado" }])).toEqual({
            actorId: "user:alice",
            name: "Alice Prado",
        });
        expect(memberLineOwner(memberLine, [])).toEqual({
            actorId: "user:alice",
            name: "alice",
        });
        expect(
            memberLineOwner(memberLine, [{ actorId: "user:alice", name: "   " }]),
        ).toEqual({ actorId: "user:alice", name: "alice" });
        expect(memberLineOwner(conversation("conv_agent"), [])).toBeNull();
    });

    it("loads people only for a member line and resolves the owner", async () => {
        const server = new FakeServer()
            .respond("GET", "/admin/v1/orgs/org_1/members", {
                status: 200,
                body: {
                    items: [
                        {
                            department_id: "dep_1",
                            actor_ids: ["user:alice"],
                            actors: [{ actor_id: "user:alice", display_name: "Alice Prado" }],
                        },
                    ],
                    next_cursor: null,
                },
            })
            .install();
        const { result, rerender } = renderHook(
            ({ value }: { value: InboxConversation | null }) => useMemberLineOwner(value),
            { initialProps: { value: memberLine as InboxConversation | null } },
        );

        await waitFor(() => {
            expect(result.current).toEqual({ actorId: "user:alice", name: "Alice Prado" });
        });
        expect(server.callsFor("GET", "/members")).toHaveLength(1);

        rerender({ value: conversation("conv_agent") });
        expect(result.current).toBeNull();
        expect(server.callsFor("GET", "/members")).toHaveLength(1);

        rerender({ value: null });
        expect(result.current).toBeNull();
    });
});

describe("mine scope and closed conversations", () => {
    const mineFilters: InboxFilters = { ...EMPTY_INBOX_FILTERS, scope: "mine" };
    const openMine: InboxConversation = {
        ...conversation("conv_open"),
        assignee_id: "actor_1",
    };
    const closedMine: InboxConversation = {
        ...conversation("conv_closed"),
        status: "closed",
        assignee_id: "actor_1",
    };

    it("sends assignee=me in mine scope and keeps an explicit closed status for the server contract", () => {
        expect(buildInboxQuery(mineFilters)).toMatchObject({ assignee: "me" });
        expect(buildInboxQuery(mineFilters)).not.toHaveProperty("status");
        expect(buildInboxQuery({ ...mineFilters, status: "closed" })).toMatchObject({
            assignee: "me",
            status: "closed",
        });
    });

    it("sends status=closed in the closed scope", () => {
        expect(buildInboxQuery({ ...EMPTY_INBOX_FILTERS, scope: "closed" })).toMatchObject({
            status: "closed",
        });
    });

    it("always sends line=company so personal lines stay out of every Atendimento scope", () => {
        const scopes: InboxFilters["scope"][] = ["all", "queue", "mine", "ai", "closed"];
        for (const scope of scopes) {
            expect(buildInboxQuery({ ...EMPTY_INBOX_FILTERS, scope }).line).toBe("company");
        }
        expect(
            buildInboxQuery({
                ...EMPTY_INBOX_FILTERS,
                scope: "mine",
                department: "dep_1",
                unread: true,
                search: "ana",
            }),
        ).toMatchObject({ line: "company", department: "dep_1", unread: true, q: "ana" });
    });

    it("counts closed conversations in the fallback counter", () => {
        expect(inboxCounts([openMine, closedMine], "actor_1").closed).toBe(1);
    });

    it("counts a closed assigned conversation in neither mine nor the mine group", () => {
        const items = [openMine, closedMine];
        expect(inboxCounts(items, "actor_1").mine).toBe(1);
        const groups = partitionInbox(items, "actor_1", closedMine.last_message_at ?? 0);
        expect(groups.mine.map((item) => item.id)).toEqual(["conv_open"]);
        expect(groups.closedToday.map((item) => item.id)).toEqual(["conv_closed"]);
    });
});

describe("useInboxConversations refresh", () => {
    it("refreshes silently without showing the skeleton and updates counts", async () => {
        api.listConversations
            .mockResolvedValueOnce(page([conversation("conv_1")], 0))
            .mockResolvedValueOnce(page([conversation("conv_1", 2)], 1));
        const { result } = renderHook(() =>
            useInboxConversations("org_1", EMPTY_INBOX_FILTERS),
        );
        await waitFor(() => expect(result.current.loading).toBe(false));
        expect(result.current.items[0]?.unread).toBe(0);

        act(() => result.current.refresh());
        expect(result.current.loading).toBe(false);
        await waitFor(() => expect(result.current.items[0]?.unread).toBe(2));
        expect(result.current.counts?.unread).toBe(1);
        expect(result.current.loading).toBe(false);
    });

    it("ignores a stale refresh response that resolves after a newer one", async () => {
        api.listConversations.mockResolvedValueOnce(page([conversation("conv_1")], 0));
        const { result } = renderHook(() =>
            useInboxConversations("org_1", EMPTY_INBOX_FILTERS),
        );
        await waitFor(() => expect(result.current.loading).toBe(false));

        let resolveFirst: (value: InboxPage) => void = () => undefined;
        let resolveSecond: (value: InboxPage) => void = () => undefined;
        api.listConversations
            .mockImplementationOnce(
                () =>
                    new Promise<InboxPage>((resolve) => {
                        resolveFirst = resolve;
                    }),
            )
            .mockImplementationOnce(
                () =>
                    new Promise<InboxPage>((resolve) => {
                        resolveSecond = resolve;
                    }),
            );

        act(() => result.current.refresh());
        act(() => result.current.refresh());
        await act(async () => {
            resolveSecond(page([conversation("conv_new", 1)], 1));
        });
        await waitFor(() => expect(result.current.items[0]?.id).toBe("conv_new"));

        await act(async () => {
            resolveFirst(page([conversation("conv_old", 9)], 9));
        });
        expect(result.current.items[0]?.id).toBe("conv_new");
        expect(result.current.counts?.unread).toBe(1);
    });

    it("keeps the new filter and clears loading when the filter changes while a refresh is in flight", async () => {
        api.listConversations.mockResolvedValueOnce(page([conversation("conv_a")], 0));
        const { result, rerender } = renderHook(
            ({ filters }: { filters: InboxFilters }) =>
                useInboxConversations("org_1", filters),
            { initialProps: { filters: EMPTY_INBOX_FILTERS } },
        );
        await waitFor(() => expect(result.current.loading).toBe(false));
        const staleRefresh = result.current.refresh;

        let resolveFiltered: (value: InboxPage) => void = () => undefined;
        let resolveRefresh: (value: InboxPage) => void = () => undefined;
        api.listConversations
            .mockImplementationOnce(
                () =>
                    new Promise<InboxPage>((resolve) => {
                        resolveFiltered = resolve;
                    }),
            )
            .mockImplementationOnce(
                () =>
                    new Promise<InboxPage>((resolve) => {
                        resolveRefresh = resolve;
                    }),
            );

        rerender({ filters: { ...EMPTY_INBOX_FILTERS, department: "dep_2" } });
        await waitFor(() => expect(result.current.loading).toBe(true));
        act(() => staleRefresh());
        const refreshQuery = api.listConversations.mock.calls[2]?.[1] as InboxQuery;

        await act(async () => {
            resolveRefresh(
                refreshQuery.department === "dep_2"
                    ? page([conversation("conv_b")], 0)
                    : page([conversation("conv_a")], 0),
            );
        });
        await act(async () => {
            resolveFiltered(page([conversation("conv_b")], 0));
        });

        expect(result.current.items.map((item) => item.id)).toEqual(["conv_b"]);
        expect(result.current.loading).toBe(false);
        expect(refreshQuery.department).toBe("dep_2");
    });

    it("keeps loaded pages and latest counts across a refresh after load more", async () => {
        const firstPage = Array.from({ length: 40 }, (_, index) =>
            conversation(`conv_${index + 1}`),
        );
        const secondPage = Array.from({ length: 20 }, (_, index) =>
            conversation(`conv_${index + 41}`),
        );
        const allItems = [...firstPage, ...secondPage];
        const counts = (unread: number) => ({
            all: 60,
            queue: 0,
            mine: 0,
            ai: 0,
            unread,
            closed: 0,
        });
        api.listConversations.mockImplementation((_org: string, query: InboxQuery = {}) => {
            if (query.cursor === "cursor_2") {
                return Promise.resolve({
                    items: secondPage,
                    next_cursor: null,
                    counts: counts(1),
                });
            }
            if ((query.limit ?? 0) > 40) {
                return Promise.resolve({
                    items: allItems,
                    next_cursor: null,
                    counts: counts(4),
                });
            }
            return Promise.resolve({
                items: firstPage,
                next_cursor: "cursor_2",
                counts: counts(0),
            });
        });
        const { result } = renderHook(() =>
            useInboxConversations("org_1", EMPTY_INBOX_FILTERS),
        );
        await waitFor(() => expect(result.current.loading).toBe(false));
        expect(result.current.items).toHaveLength(40);
        expect(result.current.nextCursor).toBe("cursor_2");

        act(() => result.current.loadMore());
        await waitFor(() => expect(result.current.items).toHaveLength(60));
        expect(result.current.items.some((item) => item.id === "conv_55")).toBe(true);

        await act(async () => {
            result.current.refresh();
        });
        const refreshQuery = api.listConversations.mock.calls[2]?.[1] as InboxQuery;
        expect(result.current.items).toHaveLength(60);
        expect(result.current.items.some((item) => item.id === "conv_55")).toBe(true);
        expect(result.current.counts?.unread).toBe(4);
        expect(result.current.loading).toBe(false);
        expect(refreshQuery.limit).toBe(60);
    });

    it("does not overwrite the newer filter result when a stale refresh fires after the change", async () => {
        api.listConversations
            .mockResolvedValueOnce(page([conversation("conv_a")], 0))
            .mockResolvedValueOnce(page([conversation("conv_b")], 0))
            .mockImplementation((_org: string, query: InboxQuery = {}) =>
                Promise.resolve(
                    query.department === "dep_2"
                        ? page([conversation("conv_b")], 0)
                        : page([conversation("conv_a")], 0),
                ),
            );
        const { result, rerender } = renderHook(
            ({ filters }: { filters: InboxFilters }) =>
                useInboxConversations("org_1", filters),
            { initialProps: { filters: EMPTY_INBOX_FILTERS } },
        );
        await waitFor(() => expect(result.current.loading).toBe(false));
        const staleRefresh = result.current.refresh;

        rerender({ filters: { ...EMPTY_INBOX_FILTERS, department: "dep_2" } });
        await waitFor(() =>
            expect(result.current.items.map((item) => item.id)).toEqual(["conv_b"]),
        );
        await waitFor(() => expect(result.current.loading).toBe(false));

        await act(async () => {
            staleRefresh();
        });
        const lastCall = api.listConversations.mock.calls[api.listConversations.mock.calls.length - 1];
        expect(result.current.items.map((item) => item.id)).toEqual(["conv_b"]);
        expect(result.current.loading).toBe(false);
        expect(lastCall?.[1]).toMatchObject({ department: "dep_2" });
    });

    it("ignores a refresh response from the previous filter that arrives after the new result", async () => {
        api.listConversations.mockResolvedValueOnce(page([conversation("conv_a")], 0));
        const { result, rerender } = renderHook(
            ({ filters }: { filters: InboxFilters }) =>
                useInboxConversations("org_1", filters),
            { initialProps: { filters: EMPTY_INBOX_FILTERS } },
        );
        await waitFor(() => expect(result.current.loading).toBe(false));

        let resolveOldRefresh: (value: InboxPage) => void = () => undefined;
        let resolveNewFilter: (value: InboxPage) => void = () => undefined;
        api.listConversations
            .mockImplementationOnce(
                () =>
                    new Promise<InboxPage>((resolve) => {
                        resolveOldRefresh = resolve;
                    }),
            )
            .mockImplementationOnce(
                () =>
                    new Promise<InboxPage>((resolve) => {
                        resolveNewFilter = resolve;
                    }),
            );

        act(() => result.current.refresh());
        rerender({ filters: { ...EMPTY_INBOX_FILTERS, department: "dep_2" } });
        await act(async () => {
            resolveNewFilter(page([conversation("conv_new")], 0));
        });
        expect(result.current.items.map((item) => item.id)).toEqual(["conv_new"]);

        await act(async () => {
            resolveOldRefresh(page([conversation("conv_old")], 9));
        });
        expect(result.current.items.map((item) => item.id)).toEqual(["conv_new"]);
        expect(result.current.loading).toBe(false);
    });
});

describe("applyInboxEvent unread seam", () => {
    function state(): InboxListState {
        return {
            items: [conversation("conv_1", 2), conversation("conv_2", 0)],
            counts: { all: 2, queue: 0, mine: 0, ai: 2, unread: 1, closed: 0 },
            nextCursor: null,
        };
    }

    it("increments the item and total unread on an incoming message without a refetch", () => {
        const before = state();
        const after = applyInboxEvent(
            before,
            {
                id: 10,
                kind: "message.created",
                conversationId: "conv_2",
                data: { direction: "in", conversation_id: "conv_2" },
            },
            "actor_1",
        );
        expect(after.items[1]?.unread).toBe(1);
        expect(after.items[0]?.unread).toBe(2);
        expect(after.counts?.unread).toBe(2);
        expect(before.items[1]?.unread).toBe(0);
        const again = applyInboxEvent(
            after,
            {
                id: 17,
                kind: "message.created",
                conversationId: "conv_2",
                data: { direction: "in", conversation_id: "conv_2" },
            },
            "actor_1",
        );
        expect(again.items[1]?.unread).toBe(2);
        expect(again.counts?.unread).toBe(2);
    });

    it("ignores outbound messages and unknown conversations", () => {
        const before = state();
        expect(
            applyInboxEvent(
                before,
                {
                    id: 11,
                    kind: "message.created",
                    conversationId: "conv_2",
                    data: { direction: "out", conversation_id: "conv_2" },
                },
                "actor_1",
            ),
        ).toBe(before);
        expect(
            applyInboxEvent(
                before,
                {
                    id: 12,
                    kind: "message.created",
                    conversationId: "conv_missing",
                    data: { direction: "in", conversation_id: "conv_missing" },
                },
                "actor_1",
            ),
        ).toBe(before);
    });

    it("clears the item and total unread on my own read.updated", () => {
        const after = applyInboxEvent(
            state(),
            {
                id: 13,
                kind: "read.updated",
                conversationId: "conv_1",
                data: { actor_id: "actor_1", conversation_id: "conv_1" },
            },
            "actor_1",
        );
        expect(after.items[0]?.unread).toBe(0);
        expect(after.counts?.unread).toBe(0);
    });

    it("keeps my unread when another actor reads the conversation", () => {
        const before = state();
        expect(
            applyInboxEvent(
                before,
                {
                    id: 14,
                    kind: "read.updated",
                    conversationId: "conv_1",
                    data: { actor_id: "actor_2", conversation_id: "conv_1" },
                },
                "actor_1",
            ),
        ).toBe(before);
    });

    it("applies through the hook immediately and does not refetch the list", async () => {
        api.listConversations.mockResolvedValue(page([conversation("conv_1", 0)], 0));
        const { result } = renderHook(() =>
            useInboxConversations("org_1", EMPTY_INBOX_FILTERS),
        );
        await waitFor(() => expect(result.current.loading).toBe(false));
        const calls = api.listConversations.mock.calls.length;

        act(() => {
            result.current.applyEvent(
                {
                    id: 15,
                    kind: "message.created",
                    conversationId: "conv_1",
                    data: { direction: "in", conversation_id: "conv_1" },
                },
                "actor_1",
            );
        });
        expect(result.current.items[0]?.unread).toBe(1);
        expect(result.current.counts?.unread).toBe(1);
        expect(api.listConversations.mock.calls.length).toBe(calls);

        act(() => {
            result.current.applyEvent(
                {
                    id: 16,
                    kind: "read.updated",
                    conversationId: "conv_1",
                    data: { actor_id: "actor_1", conversation_id: "conv_1" },
                },
                "actor_1",
            );
        });
        expect(result.current.items[0]?.unread).toBe(0);
        expect(result.current.counts?.unread).toBe(0);
        expect(api.listConversations.mock.calls.length).toBe(calls);
    });
});

describe("conversationName", () => {
    it("shows the peer formatted when the conversation has no client name", () => {
        expect(
            conversationName({ ...conversation("conv_1"), external_peer: "5521973900086" }),
        ).toBe("+55 (21) 97390-0086");
    });

    it("prefers the client name over the peer", () => {
        expect(
            conversationName({
                ...conversation("conv_1"),
                external_peer: "5521973900086",
                client_name: "Ana Paula",
            }),
        ).toBe("Ana Paula");
    });

    it.each(["123@lid", "120363000000000000@g.us", "site-peer", "11988887777"])(
        "keeps the peer %j as it is",
        (peer) => {
            expect(
                conversationName({ ...conversation("conv_1"), external_peer: peer }),
            ).toBe(peer);
        },
    );

    it("returns an empty string without a client name or a peer", () => {
        expect(
            conversationName({ ...conversation("conv_1"), external_peer: null }),
        ).toBe("");
        expect(
            conversationName({ ...conversation("conv_1"), external_peer: "   " }),
        ).toBe("");
    });
});

describe("whatsapp number map for the Inbox", () => {
    const whatsapp = (id: string, phone: string) => ({
        id,
        agent_id: "agent_1",
        kind: "whatsapp",
        status: "active",
        connection_state: "connected",
        version: 1,
        has_secret: true,
        configuration: { phone },
    });

    it("maps every WhatsApp integration id to its formatted phone", () => {
        const map = whatsappNumberMap([
            whatsapp("int_1", "5521973900086"),
            whatsapp("int_2", "+5511999999999"),
            {
                ...whatsapp("int_site", "5521973900086"),
                kind: "webchat",
            },
        ]);

        expect(map.get("int_1")).toBe("+55 (21) 97390-0086");
        expect(map.get("int_2")).toBe("+55 (11) 99999-9999");
        expect(map.has("int_site")).toBe(false);
        expect(hasMultipleWhatsappNumbers(map)).toBe(true);
    });

    it("requires two distinct numbers before showing via", () => {
        expect(
            hasMultipleWhatsappNumbers(
                whatsappNumberMap([whatsapp("int_1", "5521973900086")]),
            ),
        ).toBe(false);
        const duplicate = whatsappNumberMap([
            whatsapp("int_1", "5521973900086"),
            whatsapp("int_2", "+5521973900086"),
        ]);
        expect(hasMultipleWhatsappNumbers(duplicate)).toBe(false);
        expect(
            viaNumberFor({ ...conversation("conv_1"), integration_id: "int_1" }, duplicate),
        ).toBeUndefined();
    });

    it("returns the number of the conversation integration only with two or more numbers", () => {
        const single = whatsappNumberMap([whatsapp("int_1", "5521973900086")]);
        expect(
            viaNumberFor({ ...conversation("conv_1"), integration_id: "int_1" }, single),
        ).toBeUndefined();

        const multiple = whatsappNumberMap([
            whatsapp("int_1", "5521973900086"),
            whatsapp("int_2", "+5511999999999"),
        ]);
        expect(
            viaNumberFor({ ...conversation("conv_1"), integration_id: "int_1" }, multiple),
        ).toBe("+55 (21) 97390-0086");
        expect(
            viaNumberFor({ ...conversation("conv_1"), integration_id: null }, multiple),
        ).toBeUndefined();
        expect(
            viaNumberFor({ ...conversation("conv_1"), integration_id: "int_missing" }, multiple),
        ).toBeUndefined();
    });
});

describe("inbox config entities refresh", () => {
    const START = new Date("2026-12-19T12:00:00Z");
    const missingDepartment = {
        id: "dep_new",
        org_id: "org_1",
        name: "Support",
        description: "",
        status: "active",
        created_at: 1,
        updated_at: 1,
        version: 1,
    };
    const integration = (id: string, phone: string) => ({
        id,
        agent_id: "agent_1",
        kind: "whatsapp",
        status: "active",
        connection_state: "connected",
        version: 1,
        "has_secret": true,
        configuration: { phone },
    });

    async function flush() {
        await act(async () => {
            await vi.advanceTimersByTimeAsync(0);
            for (let step = 0; step < 10; step += 1) {
                await Promise.resolve();
            }
        });
    }

    beforeEach(() => {
        vi.useFakeTimers();
        vi.setSystemTime(START);
        vi.mocked(listStructure).mockReset();
        integrationApi.listOrgIntegrations.mockReset();
        api.listConversations.mockReset();
    });

    afterEach(() => {
        vi.useRealTimers();
    });

    it("refetches departments once for an unknown referenced id and throttles focus", async () => {
        vi.mocked(listStructure)
            .mockResolvedValueOnce([])
            .mockResolvedValue([missingDepartment] as never);
        api.listConversations.mockResolvedValue(
            page([{ ...conversation("conv_1"), target_department_id: "dep_new" }], 0),
        );

        const { result } = renderHook(() => ({
            list: useInboxConversations("org_1", EMPTY_INBOX_FILTERS),
            departments: useInboxDepartments("org_1"),
        }));
        await flush();

        expect(vi.mocked(listStructure)).toHaveBeenCalledTimes(2);
        expect(result.current.departments.map((item) => item.id)).toContain("dep_new");
        expect(result.current.list.items).toHaveLength(1);
        await flush();
        expect(vi.mocked(listStructure)).toHaveBeenCalledTimes(2);

        await act(async () => {
            window.dispatchEvent(new Event("focus"));
        });
        expect(vi.mocked(listStructure)).toHaveBeenCalledTimes(2);

        await act(async () => {
            vi.setSystemTime(new Date(START.getTime() + 30_000));
            window.dispatchEvent(new Event("focus"));
        });
        await flush();
        expect(vi.mocked(listStructure)).toHaveBeenCalledTimes(3);
    });

    it("refetches WhatsApp numbers once for an unknown referenced id", async () => {
        integrationApi.listOrgIntegrations
            .mockResolvedValueOnce([integration("int_1", "5521973900086")])
            .mockResolvedValue([
                integration("int_1", "5521973900086"),
                integration("int_new", "5511999999999"),
            ]);
        api.listConversations.mockResolvedValue(
            page(
                [
                    {
                        ...conversation("conv_1"),
                        channel: "whatsapp",
                        integration_id: "int_new",
                    },
                ],
                0,
            ),
        );

        const { result } = renderHook(() => ({
            list: useInboxConversations("org_1", EMPTY_INBOX_FILTERS),
            numbers: useInboxWhatsappNumbers("org_1"),
        }));
        await flush();

        expect(integrationApi.listOrgIntegrations).toHaveBeenCalledTimes(2);
        expect(result.current.numbers.get("int_new")).toBe("+55 (11) 99999-9999");
        await flush();
        expect(integrationApi.listOrgIntegrations).toHaveBeenCalledTimes(2);
    });
});
