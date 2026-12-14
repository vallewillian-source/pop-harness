import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, renderHook, waitFor } from "@testing-library/react";
import type { ConversationMessage } from "../../api/conversation";

const api = vi.hoisted(() => ({
    loadConversation: vi.fn(),
    loadMessages: vi.fn(),
    loadTurns: vi.fn(),
}));

vi.mock("../../api/conversation", () => ({
    loadConversation: (...args: unknown[]) => api.loadConversation(...args),
    loadMessages: (...args: unknown[]) => api.loadMessages(...args),
    loadTurns: (...args: unknown[]) => api.loadTurns(...args),
}));

import { useConversationMessages } from "./useConversation";

function messages(prefix: string, from: number, count: number): ConversationMessage[] {
    return Array.from({ length: count }, (_, index) => ({
        id: `${prefix}_${String(from + index).padStart(4, "0")}`,
        org_id: "org_1",
        conversation_id: "conv_1",
        direction: "in",
        role: "user",
        origin: "human",
        author_id: null,
        author_name: null,
        text: `message ${from + index}`,
        attachments: null,
        turn_id: null,
        created_at: 1_700_000_000_000 + from + index,
    }));
}

beforeEach(() => {
    api.loadMessages.mockReset();
    api.loadConversation.mockReset();
    api.loadTurns.mockReset();
});

describe("useConversationMessages", () => {
    it("follows pages to the end on open", async () => {
        api.loadMessages.mockImplementation(
            async (_org: string, _conv: string, cursor?: string | null) => {
                if (cursor === null || cursor === undefined) {
                    return { items: messages("msg", 1, 200), next_cursor: "msg_0200" };
                }
                return { items: messages("msg", 201, 50), next_cursor: null };
            },
        );
        const { result } = renderHook(() => useConversationMessages("org_1", "conv_1"));
        await waitFor(() => expect(result.current.messages).toHaveLength(250));
        expect(api.loadMessages).toHaveBeenCalledTimes(2);
        expect(api.loadMessages.mock.calls[1]?.[2]).toBe("msg_0200");
        expect(result.current.loaded).toBe(true);
        expect(result.current.nextCursor).toBeNull();
        expect(result.current.loading).toBe(false);
    });

    it("stops at 2000 messages and keeps the cursor for load more", async () => {
        api.loadMessages.mockImplementation(
            async (_org: string, _conv: string, cursor?: string | null) => {
                const start = cursor === null || cursor === undefined ? 0 : Number(cursor.split("_")[1]);
                const items = messages("msg", start + 1, 200);
                return { items, next_cursor: items[items.length - 1]?.id ?? null };
            },
        );
        const { result } = renderHook(() => useConversationMessages("org_1", "conv_1"));
        await waitFor(() => expect(result.current.messages).toHaveLength(2000));
        expect(api.loadMessages).toHaveBeenCalledTimes(10);
        expect(result.current.nextCursor).toBe("msg_2000");

        api.loadMessages.mockResolvedValueOnce({
            items: messages("msg", 2001, 5),
            next_cursor: null,
        });
        act(() => result.current.loadMore());
        await waitFor(() => expect(result.current.messages).toHaveLength(2005));
        expect(api.loadMessages.mock.calls[10]?.[2]).toBe("msg_2000");
        expect(result.current.nextCursor).toBeNull();
    });

    it("refreshes after the newest loaded message id", async () => {
        api.loadMessages.mockResolvedValueOnce({
            items: messages("msg", 1, 2),
            next_cursor: null,
        });
        const { result } = renderHook(() => useConversationMessages("org_1", "conv_1"));
        await waitFor(() => expect(result.current.messages).toHaveLength(2));

        api.loadMessages.mockResolvedValueOnce({
            items: messages("msg", 3, 1),
            next_cursor: null,
        });
        act(() => result.current.refresh());
        await waitFor(() => expect(result.current.messages).toHaveLength(3));
        expect(api.loadMessages).toHaveBeenLastCalledWith("org_1", "conv_1", "msg_0002");
    });

    it("reports a failed initial load so the read marker stays blocked", async () => {
        api.loadMessages.mockRejectedValue(new Error("history failed"));
        const { result } = renderHook(() => useConversationMessages("org_1", "conv_1"));
        await waitFor(() => expect(result.current.loading).toBe(false));
        expect(result.current.error).not.toBeNull();
        expect(result.current.loaded).toBe(false);
    });

    it("ignores a stale page when the conversation changes quickly", async () => {
        const pending = new Map<string, (value: unknown) => void>();
        api.loadMessages.mockImplementation(
            (_org: string, conv: string) =>
                new Promise((resolve) => {
                    pending.set(conv, resolve);
                }),
        );
        const { result, rerender } = renderHook(
            ({ conv }: { conv: string }) => useConversationMessages("org_1", conv),
            { initialProps: { conv: "conv_a" } },
        );
        await waitFor(() => expect(pending.has("conv_a")).toBe(true));
        rerender({ conv: "conv_b" });
        await waitFor(() => expect(pending.has("conv_b")).toBe(true));

        await act(async () => {
            pending.get("conv_b")?.({
                items: messages("b", 1, 1),
                next_cursor: null,
            });
        });
        await waitFor(() => expect(result.current.messages[0]?.id).toBe("b_0001"));

        await act(async () => {
            pending.get("conv_a")?.({
                items: messages("a", 1, 1),
                next_cursor: null,
            });
        });
        expect(result.current.messages[0]?.id).toBe("b_0001");
    });
});
