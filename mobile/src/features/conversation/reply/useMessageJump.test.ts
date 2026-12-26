const mockReducedMotion = { current: false };

jest.mock("../../../ui/useReducedMotion", () => ({
    useReducedMotion: () => mockReducedMotion.current,
}));

import { act, renderHook } from "@testing-library/react-native";
import { Animated } from "react-native";
import type { MessageReply } from "@console/replies/types";
import {
    JUMP_HIGHLIGHT_MS,
    JUMP_RETRY_DELAY_MS,
    useMessageJump,
} from "./useMessageJump";

function linkedReply(overrides: Partial<MessageReply> = {}): MessageReply {
    return {
        message_id: "msg_orig",
        state: "linked",
        author: { kind: "contact", id: null, name: "Ana", participant_number: null },
        kind: "text",
        text: "Quoted text",
        duration_ms: null,
        file_name: null,
        protected: false,
        thumbnail: null,
        delivery: null,
        ...overrides,
    };
}

async function setup(indexByMessage: Record<string, number> = { msg_orig: 2 }) {
    const scrollToIndex = jest.fn();
    const scrollToOffset = jest.fn();
    const listRef = { current: { scrollToIndex, scrollToOffset } };
    const onJumpStart = jest.fn();
    const indexOfMessage = jest.fn((messageId: string) => indexByMessage[messageId] ?? -1);
    const { result, unmount } = await renderHook(() =>
        useMessageJump({ listRef, indexOfMessage, onJumpStart }),
    );
    jest.useFakeTimers();
    return { result, unmount, scrollToIndex, scrollToOffset, listRef, onJumpStart, indexOfMessage };
}

let timingSpy: jest.SpyInstance;

beforeEach(() => {
    mockReducedMotion.current = false;
    timingSpy = jest.spyOn(Animated, "timing").mockImplementation(
        () =>
            ({
                start: (callback?: (result: { finished: boolean }) => void) =>
                    callback?.({ finished: true }),
                stop: jest.fn(),
                reset: jest.fn(),
            }) as unknown as Animated.CompositeAnimation,
    );
});

afterEach(() => {
    timingSpy.mockRestore();
    jest.clearAllTimers();
    jest.useRealTimers();
});

describe("useMessageJump", () => {
    it("scrolls the inverted list to the original row and highlights it", async () => {
        const h = await setup();
        await act(async () => {
            h.result.current.jumpToReply(linkedReply());
        });
        expect(h.scrollToIndex).toHaveBeenCalledWith({
            index: 2,
            animated: true,
            viewPosition: 0.5,
        });
        expect(h.onJumpStart).toHaveBeenCalledTimes(1);
        expect(h.result.current.highlightedMessageId).toBe("msg_orig");
        expect(h.result.current.isJumping).toBe(true);
        expect(timingSpy).toHaveBeenCalled();
        await act(async () => {
            jest.advanceTimersByTime(JUMP_HIGHLIGHT_MS - 1);
        });
        expect(h.result.current.highlightedMessageId).toBe("msg_orig");
        await act(async () => {
            jest.advanceTimersByTime(1);
        });
        expect(h.result.current.highlightedMessageId).toBeNull();
        expect(h.result.current.isJumping).toBe(false);
    });

    it("jumps instantly without animating the highlight in reduced motion", async () => {
        mockReducedMotion.current = true;
        const h = await setup();
        await act(async () => {
            h.result.current.jumpToReply(linkedReply());
        });
        expect(h.scrollToIndex).toHaveBeenCalledWith({
            index: 2,
            animated: false,
            viewPosition: 0.5,
        });
        expect(timingSpy).not.toHaveBeenCalled();
        expect(h.result.current.highlightedMessageId).toBe("msg_orig");
        await act(async () => {
            jest.advanceTimersByTime(JUMP_HIGHLIGHT_MS);
        });
        expect(h.result.current.highlightedMessageId).toBeNull();
    });

    it("reports each unavailable state without scrolling", async () => {
        const cases: Array<[Partial<MessageReply>, "missing" | "otherConversation" | "otherChat"]> = [
            [{ state: "missing", message_id: null }, "missing"],
            [{ state: "other_conversation", message_id: null }, "otherConversation"],
            [{ state: "other_chat", message_id: null }, "otherChat"],
        ];
        const h = await setup();
        for (const [overrides, state] of cases) {
            await act(async () => {
                h.result.current.jumpToReply(linkedReply(overrides));
            });
            expect(h.result.current.notice).toEqual({
                messageId: null,
                state,
            });
            expect(h.result.current.highlightedMessageId).toBeNull();
        }
        expect(h.scrollToIndex).not.toHaveBeenCalled();
        await act(async () => {
            h.result.current.dismissNotice();
        });
        expect(h.result.current.notice).toBeNull();
    });

    it("treats a linked original that is not in the loaded rows as missing", async () => {
        const h = await setup({});
        await act(async () => {
            h.result.current.jumpToReply(linkedReply({ message_id: "msg_unknown" }));
        });
        expect(h.result.current.notice).toEqual({
            messageId: "msg_unknown",
            state: "missing",
        });
        expect(h.scrollToIndex).not.toHaveBeenCalled();
    });

    it("retries when the row was not measured yet", async () => {
        const h = await setup();
        await act(async () => {
            h.result.current.jumpToReply(linkedReply());
        });
        h.scrollToIndex.mockClear();
        await act(async () => {
            h.result.current.handleScrollToIndexFailed({
                index: 2,
                averageItemLength: 50,
            });
        });
        expect(h.scrollToOffset).toHaveBeenCalledWith({ offset: 100, animated: false });
        expect(h.scrollToIndex).not.toHaveBeenCalled();
        await act(async () => {
            jest.advanceTimersByTime(JUMP_RETRY_DELAY_MS);
        });
        expect(h.scrollToIndex).toHaveBeenCalledWith({
            index: 2,
            animated: true,
            viewPosition: 0.5,
        });
    });

    it("ignores failures for a different row and stops after the retry limit", async () => {
        const h = await setup();
        await act(async () => {
            h.result.current.jumpToReply(linkedReply());
        });
        h.scrollToIndex.mockClear();
        h.scrollToOffset.mockClear();
        await act(async () => {
            h.result.current.handleScrollToIndexFailed({
                index: 9,
                averageItemLength: 50,
            });
        });
        expect(h.scrollToOffset).not.toHaveBeenCalled();
        for (let attempt = 0; attempt < 4; attempt += 1) {
            await act(async () => {
                h.result.current.handleScrollToIndexFailed({
                    index: 2,
                    averageItemLength: 50,
                });
            });
            await act(async () => {
                jest.advanceTimersByTime(JUMP_RETRY_DELAY_MS);
            });
        }
        expect(h.scrollToIndex).toHaveBeenCalledTimes(4);
        await act(async () => {
            h.result.current.handleScrollToIndexFailed({
                index: 2,
                averageItemLength: 50,
            });
        });
        await act(async () => {
            jest.advanceTimersByTime(JUMP_RETRY_DELAY_MS);
        });
        expect(h.scrollToIndex).toHaveBeenCalledTimes(4);
    });

    it("stops the automatic retry scroll when the user starts dragging", async () => {
        const h = await setup();
        await act(async () => {
            h.result.current.jumpToReply(linkedReply());
        });
        h.scrollToIndex.mockClear();
        await act(async () => {
            h.result.current.handleScrollToIndexFailed({
                index: 2,
                averageItemLength: 50,
            });
        });
        await act(async () => {
            h.result.current.handleScrollBeginDrag();
        });
        await act(async () => {
            jest.advanceTimersByTime(JUMP_RETRY_DELAY_MS * 4);
        });
        expect(h.scrollToIndex).not.toHaveBeenCalled();
    });

    it("clears the highlight and pending retry when the jump is cancelled", async () => {
        const h = await setup();
        await act(async () => {
            h.result.current.jumpToReply(linkedReply());
        });
        await act(async () => {
            h.result.current.handleScrollToIndexFailed({
                index: 2,
                averageItemLength: 50,
            });
        });
        h.scrollToIndex.mockClear();
        await act(async () => {
            h.result.current.cancelJump();
        });
        expect(h.result.current.highlightedMessageId).toBeNull();
        expect(h.result.current.isJumping).toBe(false);
        await act(async () => {
            jest.advanceTimersByTime(JUMP_RETRY_DELAY_MS * 4);
        });
        expect(h.scrollToIndex).not.toHaveBeenCalled();
        expect(h.result.current.highlightedMessageId).toBeNull();
    });

    it("jumps again once the late link replaces the missing message", async () => {
        const h = await setup();
        await act(async () => {
            h.result.current.jumpToReply(linkedReply({ state: "missing", message_id: null }));
        });
        expect(h.result.current.notice?.state).toBe("missing");
        expect(h.scrollToIndex).not.toHaveBeenCalled();
        await act(async () => {
            h.result.current.jumpToReply(linkedReply());
        });
        expect(h.result.current.notice).toBeNull();
        expect(h.scrollToIndex).toHaveBeenCalledWith({
            index: 2,
            animated: true,
            viewPosition: 0.5,
        });
        expect(h.result.current.highlightedMessageId).toBe("msg_orig");
    });
});
