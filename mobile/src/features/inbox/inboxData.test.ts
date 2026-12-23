jest.setTimeout(20_000);
jest.mock("@console/platform", () =>
    jest.requireActual("../../platform/testPlatform").createMockPlatformModule(),
);

import { act, renderHook, waitFor } from "@testing-library/react-native";
import { setToken } from "@console/api/client";
import type { InboxConversation, InboxPage } from "@console/api/inbox";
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

import { FakeServer } from "@console/testing/server";
import { catalogText } from "@console/media/mediaText";
import {
    EMPTY_INBOX_FILTERS,
    INBOX_PAGE_LIMIT,
    applyInboxEvent,
    buildInboxQuery,
    compactDuration,
    compactStamp,
    inboxCounts,
    inboxScopeFromParam,
    memberLineOwner,
    ownerKind,
    ownerWord,
    partitionInbox,
    previewAuthor,
    relativeStamp,
    sameActor,
    useDepartmentCounts,
    useInboxConversations,
    useInboxDepartments,
    useInboxWhatsappNumbers,
    viaNumberFor,
    waitingMinutes,
    whatsappNumberMap,
    type InboxListState,
} from "./inboxData";

const NOW = Date.UTC(2026, 11, 21, 15, 0, 0);

function conversation(overrides: Partial<InboxConversation> & { id: string }): InboxConversation {
    return {
        org_id: "org_test",
        agent_id: "agent_1",
        channel: "whatsapp",
        status: "open",
        external_peer: "5511999990000",
        client_name: "Ana Paula",
        agent_name: "Bia",
        agent: { id: "agent_1", name: "Bia" },
        summary: null,
        target_department_id: "dep_1",
        assignee_id: null,
        version: 1,
        created_at: NOW - 600_000,
        updated_at: NOW - 60_000,
        last_message_at: NOW - 60_000,
        last_message: { text: "Hello", at: NOW - 60_000, origin: "client", author_name: null },
        unread: 0,
        ...overrides,
    };
}

function translate(key: string, params?: Record<string, string | number>): string {
    if (params === undefined) return key;
    return Object.entries(params).reduce(
        (text, [name, value]) => text.replace(`{${name}}`, String(value)),
        key,
    );
}

beforeEach(() => {
    setToken("poph_test_token");
});

afterEach(() => {
    setToken(null);
});

describe("inbox query and filters", () => {
    it("builds a company-line query for every scope", () => {
        expect(buildInboxQuery(EMPTY_INBOX_FILTERS)).toEqual({
            limit: INBOX_PAGE_LIMIT,
            sort: "recent",
            line: "company",
        });
        expect(buildInboxQuery({ ...EMPTY_INBOX_FILTERS, scope: "queue" })).toMatchObject({
            queue: true,
            line: "company",
        });
        expect(buildInboxQuery({ ...EMPTY_INBOX_FILTERS, scope: "mine" })).toMatchObject({
            assignee: "me",
            line: "company",
        });
        expect(buildInboxQuery({ ...EMPTY_INBOX_FILTERS, scope: "mine" })).not.toHaveProperty(
            "status",
        );
        expect(buildInboxQuery({ ...EMPTY_INBOX_FILTERS, scope: "ai" })).toMatchObject({
            status: "open",
            unassigned: true,
            line: "company",
        });
        expect(buildInboxQuery({ ...EMPTY_INBOX_FILTERS, scope: "closed" })).toMatchObject({
            status: "closed",
            line: "company",
        });
        expect(
            buildInboxQuery({
                ...EMPTY_INBOX_FILTERS,
                scope: "mine",
                status: "closed",
                channel: "whatsapp",
                department: "dep_2",
                unread: true,
                search: " ana ",
            }),
        ).toMatchObject({
            assignee: "me",
            status: "closed",
            channel: "whatsapp",
            department: "dep_2",
            unread: true,
            q: "ana",
            line: "company",
        });
    });

    it("normalizes the scope search parameter", () => {
        expect(inboxScopeFromParam("queue")).toBe("queue");
        expect(inboxScopeFromParam("mine")).toBe("mine");
        expect(inboxScopeFromParam("ai")).toBe("ai");
        expect(inboxScopeFromParam("closed")).toBe("closed");
        expect(inboxScopeFromParam("bogus")).toBe("all");
        expect(inboxScopeFromParam(null)).toBe("all");
    });
});

describe("owner and counters", () => {
    it("classifies owners and compares actor ids with or without the user prefix", () => {
        expect(sameActor("user:alice", "alice")).toBe(true);
        expect(sameActor("user:alice", "user:bob")).toBe(false);
        expect(ownerKind(conversation({ id: "a", status: "closed" }), "actor_1")).toBe("closed");
        expect(
            ownerKind(conversation({ id: "b", status: "transferred" }), "actor_1"),
        ).toBe("queue");
        expect(
            ownerKind(conversation({ id: "c", owner_type: "queue" }), "actor_1"),
        ).toBe("queue");
        expect(
            ownerKind(
                conversation({ id: "d", status: "open", assignee_id: "user:actor_1" }),
                "actor_1",
            ),
        ).toBe("human-you");
        expect(
            ownerKind(
                conversation({ id: "e", status: "open", assignee_id: "actor_2" }),
                "actor_1",
            ),
        ).toBe("human-other");
        expect(ownerKind(conversation({ id: "f", status: "open" }), "actor_1")).toBe("ai");
    });

    it("partitions the list into queue, mine, active and closed today", () => {
        const queueOld = conversation({
            id: "queue_old",
            status: "transferred",
            owner_type: "queue",
            transferred_at: NOW - 10 * 60_000,
            last_message_at: NOW - 10 * 60_000,
        });
        const queueNew = conversation({
            id: "queue_new",
            status: "transferred",
            owner_type: "queue",
            transferred_at: NOW - 2 * 60_000,
            last_message_at: NOW - 2 * 60_000,
        });
        const mine = conversation({
            id: "mine",
            assignee_id: "actor_1",
            assignee: { id: "actor_1", name: "Marina Souza" },
            last_message_at: NOW - 5 * 60_000,
        });
        const active = conversation({ id: "active", last_message_at: NOW - 30_000 });
        const closedToday = conversation({
            id: "closed_today",
            status: "closed",
            closed_by_name: "Marina Souza",
            last_message_at: NOW - 60_000,
        });
        const closedOld = conversation({
            id: "closed_old",
            status: "closed",
            last_message_at: NOW - 72 * 3_600_000,
            last_message: {
                text: "Old",
                at: NOW - 72 * 3_600_000,
                origin: "client",
                author_name: null,
            },
        });
        const items = [active, queueNew, closedOld, mine, queueOld, closedToday];
        const groups = partitionInbox(items, "actor_1", NOW);
        expect(groups.queue.map((item) => item.id)).toEqual(["queue_old", "queue_new"]);
        expect(groups.mine.map((item) => item.id)).toEqual(["mine"]);
        expect(groups.active.map((item) => item.id)).toEqual(["active"]);
        expect(groups.closedToday.map((item) => item.id)).toEqual(["closed_today"]);
        expect(inboxCounts(items, "actor_1")).toEqual({
            all: 6,
            queue: 2,
            mine: 1,
            ai: 1,
            unread: 0,
            closed: 2,
        });
        expect(inboxCounts(items, "actor_1", {
            all: 9,
            queue: 3,
            mine: 4,
            ai: 5,
            unread: 6,
            closed: 7,
        })).toEqual({ all: 9, queue: 3, mine: 4, ai: 5, unread: 6, closed: 7 });
    });
});

describe("live inbox events", () => {
    function listState(items: InboxConversation[], unreadCount: number): InboxListState {
        return {
            items,
            counts: { all: items.length, queue: 0, mine: 0, ai: items.length, unread: unreadCount, closed: 0 },
            nextCursor: null,
        };
    }

    it("increments unread on inbound messages and ignores outbound messages", () => {
        const state = listState([conversation({ id: "conv_1", unread: 0 })], 0);
        const inbound = {
            id: 1,
            kind: "message.created",
            conversationId: "conv_1",
            data: { direction: "in" },
        };
        const next = applyInboxEvent(state, inbound, "actor_1");
        expect(next.items[0]?.unread).toBe(1);
        expect(next.counts?.unread).toBe(1);
        const outbound = applyInboxEvent(
            next,
            { ...inbound, id: 2, data: { direction: "out" } },
            "actor_1",
        );
        expect(outbound).toBe(next);
    });

    it("clears unread only for the acting reader", () => {
        const state = listState([conversation({ id: "conv_1", unread: 2 })], 1);
        const read = {
            id: 3,
            kind: "read.updated",
            conversationId: "conv_1",
            data: { actor_id: "user:other" },
        };
        expect(applyInboxEvent(state, read, "actor_1")).toBe(state);
        const cleared = applyInboxEvent(
            state,
            { ...read, id: 4, data: { actor_id: "user:actor_1" } },
            "actor_1",
        );
        expect(cleared.items[0]?.unread).toBe(0);
        expect(cleared.counts?.unread).toBe(0);
        const withoutActor = applyInboxEvent(
            state,
            { ...read, id: 5, data: {} },
            "actor_1",
        );
        expect(withoutActor.items[0]?.unread).toBe(0);
    });
});

describe("timestamps and labels", () => {
    it("formats relative and compact stamps", () => {
        expect(relativeStamp(NOW - 20_000, NOW, translate)).toBe("inbox.relativeNow");
        expect(relativeStamp(NOW - 5 * 60_000, NOW, translate)).toBe("inbox.relativeMinutes");
        expect(compactStamp(NOW - 5 * 60_000, NOW, translate)).toBe("inbox.durationMinutes");
        expect(compactStamp(NOW - 26 * 3_600_000, NOW, translate)).toBe(
            "inbox.relativeYesterday",
        );
        expect(compactDuration(120, translate)).toBe("inbox.durationHours");
        expect(compactDuration(60 * 30, translate)).toBe("inbox.durationDays");
    });

    it("computes waiting minutes with a one minute floor", () => {
        expect(
            waitingMinutes(
                conversation({ id: "q", status: "transferred", transferred_at: NOW - 125_000 }),
                NOW,
            ),
        ).toBe(2);
        expect(
            waitingMinutes(
                conversation({ id: "q2", status: "transferred", transferred_at: NOW - 10_000 }),
                NOW,
            ),
        ).toBe(1);
    });

    it("builds preview author labels for client, agent, human and no-assistant lines", () => {
        expect(
            previewAuthor(
                conversation({
                    id: "c1",
                    last_message: { text: "Hi", at: NOW, origin: "client", author_name: null },
                }),
                "Marina Souza",
                translate,
                "No assistant",
            ),
        ).toEqual({ author: null, text: "Hi" });
        expect(
            previewAuthor(
                conversation({
                    id: "c_device",
                    last_message: {
                        text: "Sent from phone",
                        at: NOW,
                        origin: "device",
                        author_name: "Marina Souza",
                    },
                }),
                "Marina Souza",
                translate,
                "No assistant",
            ),
        ).toEqual({ author: "conversation.authorDevice", text: "Sent from phone" });
        expect(
            previewAuthor(
                conversation({
                    id: "c2",
                    last_message: { text: "Help", at: NOW, origin: "agent", author_name: "Bia" },
                }),
                "Marina Souza",
                translate,
                "No assistant",
            ),
        ).toEqual({ author: "Bia", text: "Help" });
        expect(
            previewAuthor(
                conversation({
                    id: "c3",
                    agent_id: null,
                    last_message: { text: "Help", at: NOW, origin: "agent", author_name: "Bia" },
                }),
                "Marina Souza",
                translate,
                "No assistant",
            ),
        ).toEqual({ author: "No assistant", text: "Help" });
        expect(
            previewAuthor(
                conversation({
                    id: "c4",
                    last_message: {
                        text: "Done",
                        at: NOW,
                        origin: "human",
                        author_name: "Marina Souza",
                    },
                }),
                "Marina Souza",
                translate,
                "No assistant",
            ),
        ).toEqual({ author: "inbox.previewYou", text: "Done" });
        expect(
            previewAuthor(
                conversation({ id: "c5", last_message: undefined, summary: "Summary" }),
                "Marina Souza",
                translate,
                "No assistant",
            ),
        ).toEqual({ author: null, text: "Summary" });
        expect(
            previewAuthor(
                conversation({ id: "c6", last_message: undefined, summary: null }),
                "Marina Souza",
                translate,
                "No assistant",
            ),
        ).toEqual({ author: null, text: "inbox.noPreview" });
    });

    it("builds media previews from caption, transcription and kind in both locales", () => {
        const preview = (
            text: string,
            media: NonNullable<InboxConversation["last_message"]>["media"],
        ) =>
            previewAuthor(
                conversation({
                    id: "c_media",
                    last_message: {
                        text,
                        at: NOW,
                        origin: "client",
                        author_name: null,
                        media,
                    },
                }),
                "Marina Souza",
                translate,
                "No assistant",
                "en-US",
            );
        expect(preview("", { kind: "image" })).toEqual({ author: null, text: "Photo" });
        expect(
            previewAuthor(
                conversation({
                    id: "c_media_pt",
                    last_message: {
                        text: "",
                        at: NOW,
                        origin: "client",
                        author_name: null,
                        media: { kind: "audio", duration_ms: 42_000 },
                    },
                }),
                "Marina Souza",
                translate,
                "No assistant",
                "pt-BR",
            ),
        ).toEqual({
            author: null,
            text: catalogText("pt-BR", "inbox.previewAudioDuration", { duration: "0:42" }),
        });
        expect(
            preview("Look at this", { kind: "audio", duration_ms: 42_000, transcription: "spoken" }),
        ).toEqual({ author: null, text: "Look at this" });
        expect(
            preview("", { kind: "audio", duration_ms: 42_000, transcription: "spoken text" }),
        ).toEqual({ author: null, text: "spoken text" });
        expect(preview("", { kind: "document", name: "report.pdf" })).toEqual({
            author: null,
            text: "Document: report.pdf",
        });
        expect(
            preview(
                "[The customer sent an audio message, which the system cannot open]",
                null,
            ),
        ).toEqual({ author: null, text: "Audio" });
    });

    it("writes owner lines for each owner kind", () => {
        expect(
            ownerWord("ai", "Bia", "", null, "", false, "No assistant", translate),
        ).toBe("inbox.ownerAiLine");
        expect(
            ownerWord("ai", "Bia", "", null, "", true, "No assistant", translate),
        ).toBe("No assistant");
        expect(
            ownerWord("human-you", "Bia", "Marina", null, "", false, "", translate),
        ).toBe("inbox.ownerYouLine");
        expect(
            ownerWord("human-other", "Bia", "", null, "", false, "", translate),
        ).toBe("inbox.ownerHumanLineFallback");
        expect(
            ownerWord("queue", "Bia", "", 5, "", false, "", translate),
        ).toBe("inbox.waitingFor");
        expect(
            ownerWord("closed", "Bia", "", null, "", false, "", translate),
        ).toBe("inbox.ownerClosedLine");
        expect(
            ownerWord("closed", "Bia", "", null, "Marina", false, "", translate),
        ).toBe("inbox.ownerClosedBy");
    });

    it("resolves member line owners from the people list", () => {
        const memberLine = conversation({
            id: "member",
            agent_id: null,
            channel_owner_actor_id: "user:alice",
        });
        expect(memberLineOwner(memberLine, [])).toEqual({
            actorId: "user:alice",
            name: "alice",
        });
        expect(
            memberLineOwner(memberLine, [{ actorId: "user:alice", name: " Alice Prado " }]),
        ).toEqual({ actorId: "user:alice", name: "Alice Prado" });
        expect(
            memberLineOwner(conversation({ id: "agent_owned", channel_owner_actor_id: "user:alice" }), [
                { actorId: "user:alice", name: "Alice Prado" },
            ]),
        ).toBeNull();
    });
});

describe("whatsapp numbers", () => {
    it("shows the via number only when several numbers are connected", () => {
        const numbers = whatsappNumberMap([
            { id: "int_1", kind: "whatsapp", configuration: { phone: "5511999000001" } },
            { id: "int_2", kind: "whatsapp", configuration: { phone: "5511999000002" } },
            { id: "int_3", kind: "site", configuration: { phone: "5511999000003" } },
        ]);
        expect(numbers.size).toBe(2);
        expect(viaNumberFor(conversation({ id: "c", integration_id: "int_2" }), numbers)).toBe(
            numbers.get("int_2"),
        );
        const single = whatsappNumberMap([
            { id: "int_1", kind: "whatsapp", configuration: { phone: "5511999000001" } },
        ]);
        expect(viaNumberFor(conversation({ id: "c", integration_id: "int_1" }), single)).toBeUndefined();
    });
});

describe("inbox hooks", () => {
    it("loads conversations, paginates and refreshes silently", async () => {
        const org = "org_hook_list";
        let currentPage: InboxPage = {
            items: [
                conversation({ id: "conv_1", unread: 0 }),
                conversation({ id: "conv_2", unread: 2 }),
            ],
            counts: { all: 2, queue: 0, mine: 0, ai: 2, unread: 1, closed: 0 },
            next_cursor: "cursor_2",
        };
        const calls: string[] = [];
        new FakeServer()
            .respond("GET", `/admin/v1/orgs/${org}/conversations`, (call) => {
                calls.push(call.url);
                if (call.url.includes("cursor=cursor_2")) {
                    return {
                        status: 200,
                        body: {
                            items: [conversation({ id: "conv_3" })],
                            counts: currentPage.counts,
                            next_cursor: null,
                        },
                    };
                }
                return { status: 200, body: currentPage };
            })
            .install();
        const { result } = await renderHook(() =>
            useInboxConversations(org, EMPTY_INBOX_FILTERS),
        );
        await waitFor(() => expect(result.current.loading).toBe(false));
        expect(result.current.items.map((item) => item.id)).toEqual(["conv_1", "conv_2"]);
        expect(result.current.counts?.unread).toBe(1);
        expect(calls[0]).toContain("limit=40");
        expect(calls[0]).toContain("line=company");

        await act(async () => {
            result.current.loadMore();
        });
        await waitFor(() => expect(result.current.items).toHaveLength(3));
        expect(result.current.nextCursor).toBeNull();
        expect(calls.some((url) => url.includes("cursor=cursor_2"))).toBe(true);

        await act(async () => {
            result.current.applyEvent(
                {
                    id: 1,
                    kind: "message.created",
                    conversationId: "conv_1",
                    data: { direction: "in" },
                },
                "actor_1",
            );
        });
        expect(result.current.items[0]?.unread).toBe(1);

        currentPage = {
            items: [conversation({ id: "conv_1", unread: 0 })],
            counts: { all: 1, queue: 0, mine: 0, ai: 1, unread: 0, closed: 0 },
            next_cursor: null,
        };
        await act(async () => {
            await result.current.refresh();
        });
        await waitFor(() => expect(result.current.items).toHaveLength(1));
        expect(result.current.loading).toBe(false);
        expect(result.current.items[0]?.id).toBe("conv_1");
    });

    it("loads active departments and ignores archived ones", async () => {
        const org = "org_hook_departments";
        new FakeServer()
            .respond("GET", `/admin/v1/orgs/${org}/departments`, {
                status: 200,
                body: {
                    items: [
                        { id: "dep_1", org_id: org, name: "Reception", status: "active" },
                        { id: "dep_2", org_id: org, name: "Old", status: "archived" },
                    ],
                    next_cursor: null,
                },
            })
            .install();
        const { result } = await renderHook(() => useInboxDepartments(org));
        await waitFor(() => expect(result.current[0]?.name).toBe("Reception"));
    });

    it("loads whatsapp numbers and department counters", async () => {
        const org = "org_hook_numbers";
        new FakeServer()
            .respond("GET", `/admin/v1/orgs/${org}/integrations`, {
                status: 200,
                body: {
                    items: [
                        {
                            id: "int_1",
                            kind: "whatsapp",
                            configuration: { phone: "5511999000001" },
                        },
                        {
                            id: "int_2",
                            kind: "whatsapp",
                            configuration: { phone: "5511999000002" },
                        },
                    ],
                    next_cursor: null,
                },
            })
            .respond("GET", `/admin/v1/orgs/${org}/conversations/department-counts`, {
                status: 200,
                body: {
                    departments: [
                        {
                            department_id: "dep_1",
                            open: 3,
                            unread: 1,
                            waiting: 2,
                            activity: true,
                        },
                    ],
                },
            })
            .install();
        const numbers = await renderHook(() => useInboxWhatsappNumbers(org));
        await waitFor(() => expect(numbers.result.current?.size).toBe(2));
        const counts = await renderHook(() => useDepartmentCounts(org));
        await waitFor(() => expect(counts.result.current?.counts.dep_1?.waiting).toBe(2));
        expect(counts.result.current?.counts.dep_1?.open).toBe(3);
    });
});
