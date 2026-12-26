import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Animated, Easing } from "react-native";
import type { MessageReply } from "@console/replies/types";
import { useReducedMotion } from "../../../ui/useReducedMotion";

export const JUMP_HIGHLIGHT_MS = 1600;
export const JUMP_HIGHLIGHT_HOLD_MS = 880;
export const JUMP_RETRY_DELAY_MS = 80;
export const JUMP_MAX_RETRIES = 4;

export type JumpNoticeState = "missing" | "otherConversation" | "otherChat";

export type MessageJumpNotice = {
    messageId: string | null;
    state: JumpNoticeState;
};

export type MessageJumpList = {
    scrollToIndex: (params: { index: number; animated?: boolean; viewPosition?: number }) => void;
    scrollToOffset?: (params: { offset: number; animated?: boolean }) => void;
};

export type MessageJumpRetryInfo = {
    index: number;
    averageItemLength: number;
    highestMeasuredFrameIndex?: number;
};

export type UseMessageJumpOptions = {
    listRef: { current: MessageJumpList | null };
    indexOfMessage: (messageId: string) => number;
    onJumpStart?: () => void;
    highlightDurationMs?: number;
};

export type UseMessageJumpResult = {
    jumpToReply: (reply: MessageReply | null | undefined) => void;
    highlightedMessageId: string | null;
    highlightOpacity: Animated.Value;
    notice: MessageJumpNotice | null;
    dismissNotice: () => void;
    isJumping: boolean;
    cancelJump: () => void;
    handleScrollToIndexFailed: (info: MessageJumpRetryInfo) => void;
    handleScrollBeginDrag: () => void;
};

function noticeStateFor(reply: MessageReply): JumpNoticeState {
    if (reply.state === "other_conversation") return "otherConversation";
    if (reply.state === "other_chat") return "otherChat";
    return "missing";
}

export function useMessageJump({
    listRef,
    indexOfMessage,
    onJumpStart,
    highlightDurationMs = JUMP_HIGHLIGHT_MS,
}: UseMessageJumpOptions): UseMessageJumpResult {
    const reduceMotion = useReducedMotion();
    const highlightOpacity = useRef(new Animated.Value(1)).current;
    const highlightTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
    const retryTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
    const animation = useRef<Animated.CompositeAnimation | null>(null);
    const pendingIndex = useRef<number | null>(null);
    const retryCount = useRef(0);
    const mounted = useRef(true);
    const [highlightedMessageId, setHighlightedMessageId] = useState<string | null>(null);
    const [notice, setNotice] = useState<MessageJumpNotice | null>(null);
    const [isJumping, setIsJumping] = useState(false);

    useEffect(() => {
        mounted.current = true;
        return () => {
            mounted.current = false;
            if (highlightTimer.current !== null) clearTimeout(highlightTimer.current);
            if (retryTimer.current !== null) clearTimeout(retryTimer.current);
            animation.current?.stop();
        };
    }, []);

    const clearPendingTimers = useCallback(() => {
        if (highlightTimer.current !== null) {
            clearTimeout(highlightTimer.current);
            highlightTimer.current = null;
        }
        if (retryTimer.current !== null) {
            clearTimeout(retryTimer.current);
            retryTimer.current = null;
        }
        animation.current?.stop();
        animation.current = null;
        pendingIndex.current = null;
        retryCount.current = 0;
    }, []);

    const cancelJump = useCallback(() => {
        clearPendingTimers();
        highlightOpacity.setValue(1);
        setHighlightedMessageId(null);
        setIsJumping(false);
    }, [clearPendingTimers, highlightOpacity]);

    const startHighlight = useCallback(
        (messageId: string) => {
            if (highlightTimer.current !== null) clearTimeout(highlightTimer.current);
            animation.current?.stop();
            animation.current = null;
            highlightOpacity.setValue(1);
            setHighlightedMessageId(messageId);
            setIsJumping(true);
            if (!reduceMotion && highlightDurationMs > 0) {
                const hold = Math.min(JUMP_HIGHLIGHT_HOLD_MS, Math.floor(highlightDurationMs * 0.55));
                const fade = Math.max(1, highlightDurationMs - hold);
                const next = Animated.sequence([
                    Animated.delay(hold),
                    Animated.timing(highlightOpacity, {
                        toValue: 0,
                        duration: fade,
                        easing: Easing.out(Easing.quad),
                        useNativeDriver: false,
                    }),
                ]);
                animation.current = next;
                next.start(({ finished }) => {
                    if (finished) animation.current = null;
                });
            }
            highlightTimer.current = setTimeout(() => {
                highlightTimer.current = null;
                animation.current?.stop();
                animation.current = null;
                if (!mounted.current) return;
                highlightOpacity.setValue(1);
                setHighlightedMessageId(null);
                setIsJumping(false);
            }, highlightDurationMs);
        },
        [highlightDurationMs, highlightOpacity, reduceMotion],
    );

    const jumpToReply = useCallback(
        (reply: MessageReply | null | undefined) => {
            if (reply === null || reply === undefined) return;
            const messageId =
                typeof reply.message_id === "string" && reply.message_id !== "" ? reply.message_id : null;
            const state = typeof reply.state === "string" ? reply.state : "linked";
            if (state !== "linked" || messageId === null) {
                setNotice({ messageId, state: noticeStateFor(reply) });
                return;
            }
            const index = indexOfMessage(messageId);
            if (index < 0) {
                setNotice({ messageId, state: "missing" });
                return;
            }
            clearPendingTimers();
            pendingIndex.current = index;
            setNotice(null);
            onJumpStart?.();
            startHighlight(messageId);
            listRef.current?.scrollToIndex({ index, animated: !reduceMotion, viewPosition: 0.5 });
        },
        [clearPendingTimers, indexOfMessage, listRef, onJumpStart, reduceMotion, startHighlight],
    );

    const handleScrollToIndexFailed = useCallback(
        (info: MessageJumpRetryInfo) => {
            const pending = pendingIndex.current;
            if (pending === null || pending !== info.index) return;
            if (retryCount.current >= JUMP_MAX_RETRIES) {
                pendingIndex.current = null;
                return;
            }
            retryCount.current += 1;
            const average =
                typeof info.averageItemLength === "number" && Number.isFinite(info.averageItemLength)
                    ? info.averageItemLength
                    : 0;
            listRef.current?.scrollToOffset?.({
                offset: Math.max(0, average * info.index),
                animated: false,
            });
            if (retryTimer.current !== null) clearTimeout(retryTimer.current);
            retryTimer.current = setTimeout(() => {
                retryTimer.current = null;
                if (!mounted.current) return;
                const target = pendingIndex.current;
                if (target === null) return;
                listRef.current?.scrollToIndex({ index: target, animated: !reduceMotion, viewPosition: 0.5 });
            }, JUMP_RETRY_DELAY_MS);
        },
        [listRef, reduceMotion],
    );

    const handleScrollBeginDrag = useCallback(() => {
        if (retryTimer.current !== null) {
            clearTimeout(retryTimer.current);
            retryTimer.current = null;
        }
        pendingIndex.current = null;
        retryCount.current = 0;
    }, []);

    const dismissNotice = useCallback(() => setNotice(null), []);

    return useMemo(
        () => ({
            jumpToReply,
            highlightedMessageId,
            highlightOpacity,
            notice,
            dismissNotice,
            isJumping,
            cancelJump,
            handleScrollToIndexFailed,
            handleScrollBeginDrag,
        }),
        [
            cancelJump,
            dismissNotice,
            handleScrollBeginDrag,
            handleScrollToIndexFailed,
            highlightOpacity,
            highlightedMessageId,
            isJumping,
            jumpToReply,
            notice,
        ],
    );
}
