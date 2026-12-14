import { useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, renderHook, waitFor } from "@testing-library/react";
import { ApiError } from "../../../api/client";
import type {
    ConversationMessage,
    MessageReactions,
    ReactionGroup,
} from "../../../api/conversation";

const api = vi.hoisted(() => ({
    loadMessageReactions: vi.fn(),
    setMessageReaction: vi.fn(),
    removeMessageReaction: vi.fn(),
}));

vi.mock("../../../api/conversation", () => ({
    REACTION_DEBOUNCE_MS: 50,
    loadMessageReactions: (...args: unknown[]) => api.loadMessageReactions(...args),
    setMessageReaction: (...args: unknown[]) => api.setMessageReaction(...args),
    removeMessageReaction: (...args: unknown[]) => api.removeMessageReaction(...args),
}));

import { patchMessageReactions } from "../conversationData";
import { useReactions } from "./useReactions";

const account = {
    kind: "account",
    name: null,
    operator_actor_id: "user_1",
    operator_name: "Marina Souza",
    participant_number: null,
};
const contact = {
    kind: "contact",
    name: "Ana Paula",
    operator_actor_id: null,
    operator_name: null,
    participant_number: null,
};

function message(overrides: Partial<ConversationMessage> = {}): ConversationMessage {
    return {
        id: "msg_1",
        org_id: "org_1",
        conversation_id: "conv_1",
        direction: "in",
        role: "user",
        origin: "human",
        author_id: null,
        author_name: "Ana Paula",
        text: "hello",
        attachments: null,
        turn_id: null,
        created_at: 1_700_000_000_000,
        reactions: [],
        reactions_revision: 1,
        can_react: true,
        ...overrides,
    };
}

function ownGroup(emoji: string): ReactionGroup[] {
    return [{ emoji, count: 1, reactors: [account] }];
}

function sendResult(emoji: string | null, revision: number) {
    return {
        message_id: "msg_1",
        revision,
        can_react: true,
        reactions: emoji === null ? [] : ownGroup(emoji),
    };
}

function useHarness(initial: ConversationMessage[], ready = true) {
    const [messages, setMessages] = useState(initial);
    const patchReactions = (patch: MessageReactions) =>
        setMessages((previous) => patchMessageReactions(previous, patch));
    const patchOwnReactions = (
        messageId: string,
        patch: Omit<MessageReactions, "message_id">,
    ) => setMessages((previous) =>
        patchMessageReactions(previous, { ...patch, message_id: messageId }),
    );
    const reactions = useReactions({
        orgId: "org_1",
        conversationId: "conv_1",
        messages,
        ready,
        actorId: "user_1",
        actorName: "Marina Souza",
        patchReactions,
        patchOwnReactions,
    });
    return { messages, reactions };
}

beforeEach(() => {
    api.loadMessageReactions.mockReset();
    api.setMessageReaction.mockReset();
    api.removeMessageReaction.mockReset();
});

afterEach(() => {
    vi.useRealTimers();
});

describe("useReactions send", () => {
    it("adds a reaction optimistically and settles with the server state", async () => {
        api.setMessageReaction.mockResolvedValue(sendResult("👍", 2));
        const { result } = renderHook(() => useHarness([message()]));

        act(() => result.current.reactions.choose("msg_1", "👍"));
        expect(result.current.messages[0]?.reactions).toEqual(ownGroup("👍"));
        expect(api.setMessageReaction).toHaveBeenCalledWith("org_1", "conv_1", "msg_1", "👍");

        await waitFor(() => expect(result.current.messages[0]?.reactions_revision).toBe(2));
        expect(result.current.reactions.announcement).toContain("reacted with 👍");
        expect(result.current.reactions.pendingIds.size).toBe(0);
    });

    it("replaces the current reaction with another emoji", async () => {
        api.setMessageReaction.mockResolvedValue(sendResult("😂", 2));
        const { result } = renderHook(() =>
            useHarness([message({ reactions: ownGroup("❤️") })]),
        );

        act(() => result.current.reactions.choose("msg_1", "😂"));
        await waitFor(() => expect(result.current.messages[0]?.reactions_revision).toBe(2));
        expect(api.setMessageReaction).toHaveBeenCalledWith("org_1", "conv_1", "msg_1", "😂");
        expect(result.current.reactions.announcement).toContain("changed the reaction to 😂");
    });

    it("removes the reaction when the current emoji is chosen again", async () => {
        api.removeMessageReaction.mockResolvedValue(sendResult(null, 2));
        const { result } = renderHook(() =>
            useHarness([message({ reactions: ownGroup("👍") })]),
        );

        act(() => result.current.reactions.choose("msg_1", "👍"));
        expect(result.current.messages[0]?.reactions).toEqual([]);
        expect(api.removeMessageReaction).toHaveBeenCalledWith("org_1", "conv_1", "msg_1");

        await waitFor(() => expect(result.current.messages[0]?.reactions_revision).toBe(2));
        expect(result.current.reactions.announcement).toContain("removed the reaction");
    });

    it("coalesces fast switching to the latest choice only", async () => {
        let releaseFirst: ((value: unknown) => void) | null = null;
        api.setMessageReaction.mockImplementationOnce(
            () =>
                new Promise((resolve) => {
                    releaseFirst = resolve;
                }),
        );
        api.setMessageReaction.mockResolvedValueOnce(sendResult("❤️", 2));
        const { result } = renderHook(() => useHarness([message()]));

        act(() => result.current.reactions.choose("msg_1", "👍"));
        act(() => result.current.reactions.choose("msg_1", "😂"));
        act(() => result.current.reactions.choose("msg_1", "❤️"));
        expect(api.setMessageReaction).toHaveBeenCalledTimes(1);

        await act(async () => {
            releaseFirst?.(sendResult("👍", 2));
        });
        await waitFor(() => expect(result.current.messages[0]?.reactions_revision).toBe(2));
        expect(api.setMessageReaction).toHaveBeenCalledTimes(2);
        expect(api.setMessageReaction.mock.calls[1]?.[3]).toBe("❤️");
        expect(result.current.messages[0]?.reactions).toEqual(ownGroup("❤️"));
    });

    it.each([
        [400, "invalid_emoji", "conversation.reactions.errorInvalid"],
        [403, "forbidden", "conversation.reactions.errorReadOnly"],
        [404, "not_found", "conversation.reactions.errorNotVisible"],
        [409, "conversation_closed", "conversation.reactions.errorClosed"],
        [502, "channel_send_failed", "conversation.reactions.errorChannel"],
        [504, "channel_outcome_unknown", "conversation.reactions.errorUnknown"],
    ])("rolls back and reports status %s", async (status, code, key) => {
        api.setMessageReaction.mockRejectedValueOnce(new ApiError(status, code, "no"));
        const initial = [message({ reactions: [{ emoji: "😂", count: 1, reactors: [contact] }] })];
        const { result } = renderHook(() => useHarness(initial));

        act(() => result.current.reactions.choose("msg_1", "👍"));
        expect(result.current.messages[0]?.reactions?.some((group) => group.emoji === "👍")).toBe(true);

        await waitFor(() => expect(result.current.reactions.errors["msg_1"]?.key).toBe(key));
        expect(result.current.messages[0]?.reactions).toEqual(initial[0]?.reactions);
        expect(result.current.reactions.errors["msg_1"]?.choice).toBe("👍");
        expect(result.current.reactions.pendingIds.size).toBe(0);
    });

    it("retries the failed choice after a rollback", async () => {
        api.setMessageReaction
            .mockRejectedValueOnce(new ApiError(502, "channel_send_failed", "no"))
            .mockResolvedValueOnce(sendResult("👍", 2));
        const { result } = renderHook(() => useHarness([message()]));

        act(() => result.current.reactions.choose("msg_1", "👍"));
        await waitFor(() => expect(result.current.reactions.errors["msg_1"]).toBeDefined());

        act(() => result.current.reactions.retry("msg_1"));
        await waitFor(() => expect(result.current.messages[0]?.reactions_revision).toBe(2));
        expect(api.setMessageReaction).toHaveBeenCalledTimes(2);
        expect(result.current.reactions.errors["msg_1"]).toBeUndefined();
    });
});

describe("useReactions events", () => {
    it("ignores a stale revision without fetching", async () => {
        const { result } = renderHook(() => useHarness([message()]));

        act(() =>
            result.current.reactions.noteEvent({
                conversationId: "conv_1",
                messageId: "msg_1",
                revision: 1,
            }),
        );
        await new Promise((resolve) => globalThis.setTimeout(resolve, 90));
        expect(api.loadMessageReactions).not.toHaveBeenCalled();
    });

    it("fetches by revision once and ignores a replayed event", async () => {
        api.loadMessageReactions.mockResolvedValue([
            {
                message_id: "msg_1",
                reactions: [{ emoji: "👍", count: 1, reactors: [contact] }],
                reactions_revision: 2,
                can_react: true,
            },
        ]);
        const { result } = renderHook(() => useHarness([message()]));

        act(() =>
            result.current.reactions.noteEvent({
                conversationId: "conv_1",
                messageId: "msg_1",
                revision: 2,
            }),
        );
        await waitFor(() => expect(result.current.messages[0]?.reactions_revision).toBe(2));
        expect(api.loadMessageReactions).toHaveBeenCalledTimes(1);
        expect(result.current.reactions.announcement).toContain("Ana Paula reacted with 👍");

        act(() =>
            result.current.reactions.noteEvent({
                conversationId: "conv_1",
                messageId: "msg_1",
                revision: 2,
            }),
        );
        await new Promise((resolve) => globalThis.setTimeout(resolve, 90));
        expect(api.loadMessageReactions).toHaveBeenCalledTimes(1);
    });

    it("batches events for visible messages into one read", async () => {
        api.loadMessageReactions.mockImplementation(async (_org: string, _conv: string, ids: string[]) =>
            ids.map((id) => ({
                message_id: id,
                reactions: [{ emoji: "❤️", count: 1, reactors: [contact] }],
                reactions_revision: 2,
                can_react: true,
            })),
        );
        const { result } = renderHook(() =>
            useHarness([message(), message({ id: "msg_2", created_at: 1_700_000_001_000 })]),
        );

        act(() => {
            result.current.reactions.noteEvent({
                conversationId: "conv_1",
                messageId: "msg_1",
                revision: 2,
            });
            result.current.reactions.noteEvent({
                conversationId: "conv_1",
                messageId: "msg_2",
                revision: 2,
            });
        });
        await waitFor(() => expect(api.loadMessageReactions).toHaveBeenCalledTimes(1));
        expect(api.loadMessageReactions.mock.calls[0]?.[2]).toEqual(["msg_1", "msg_2"]);
    });

    it("keeps a revision seen during the load and applies it after", async () => {
        api.loadMessageReactions.mockResolvedValue([
            {
                message_id: "msg_1",
                reactions: [{ emoji: "😮", count: 1, reactors: [contact] }],
                reactions_revision: 5,
                can_react: true,
            },
        ]);
        const { result, rerender } = renderHook(
            ({ ready }: { ready: boolean }) => useHarness([message()], ready),
            { initialProps: { ready: false } },
        );

        act(() =>
            result.current.reactions.noteEvent({
                conversationId: "conv_1",
                messageId: "msg_1",
                revision: 5,
            }),
        );
        await new Promise((resolve) => globalThis.setTimeout(resolve, 90));
        expect(api.loadMessageReactions).not.toHaveBeenCalled();

        rerender({ ready: true });
        await waitFor(() => expect(result.current.messages[0]?.reactions_revision).toBe(5));
        expect(api.loadMessageReactions).toHaveBeenCalledTimes(1);
    });
});
