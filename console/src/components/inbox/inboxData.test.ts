import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, renderHook, waitFor } from "@testing-library/react";
import type { InboxConversation, InboxPage } from "../../api/inbox";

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

vi.mock("../../api/structure", () => ({
    listStructure: vi.fn(async () => []),
}));

import { EMPTY_INBOX_FILTERS, useInboxConversations } from "./inboxData";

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
        counts: { all: items.length, queue: 0, mine: 0, ai: 0, unread },
    };
}

beforeEach(() => {
    api.listConversations.mockReset();
    api.loadDepartmentCounts.mockReset();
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
});
