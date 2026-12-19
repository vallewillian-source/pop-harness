import { useCallback, useEffect, useRef, useState } from "react";
import {
    loadConversation,
    loadMessageReactions,
    loadMessages,
    loadTurns,
    type ConversationMessage,
    type ConversationTurn,
    type MessageReactions,
} from "../../api/conversation";
import type { InboxConversation } from "../../api/inbox";
import { mergeMessages, patchMessageReactions, runningTurn } from "./conversationData";

export const TURN_POLL_MS = 3000;

export const MESSAGE_AUTO_LIMIT = 2000;

export type ConversationDetailState = {
    conversation: InboxConversation | null;
    loading: boolean;
    error: unknown;
    reload: () => void;
    apply: (conversation: InboxConversation) => void;
};

export function useConversationDetail(
    orgId: string,
    conversationId: string,
): ConversationDetailState {
    const [conversation, setConversation] = useState<InboxConversation | null>(null);
    const [loading, setLoading] = useState(true);
    const [error, setError] = useState<unknown>(null);
    const [tick, setTick] = useState(0);

    useEffect(() => {
        let active = true;
        setError(null);
        loadConversation(orgId, conversationId)
            .then((loaded) => {
                if (!active) return;
                setConversation(loaded);
                setLoading(false);
            })
            .catch((failure: unknown) => {
                if (!active) return;
                setConversation(null);
                setError(failure);
                setLoading(false);
            });
        return () => {
            active = false;
        };
    }, [orgId, conversationId, tick]);

    const reload = useCallback(() => setTick((value) => value + 1), []);
    const apply = useCallback((next: InboxConversation) => setConversation(next), []);

    return { conversation, loading, error, reload, apply };
}

export type ConversationMessagesState = {
    messages: ConversationMessage[];
    nextCursor: string | null;
    loading: boolean;
    loadingMore: boolean;
    loaded: boolean;
    error: unknown;
    reload: () => void;
    refresh: () => void;
    refreshReactions: () => void;
    loadMore: () => void;
    append: (message: ConversationMessage) => void;
    patchReactions: (patch: MessageReactions) => void;
    patchOwnReactions: (
        messageId: string,
        patch: Omit<MessageReactions, "message_id">,
    ) => void;
};

export function useConversationMessages(
    orgId: string,
    conversationId: string,
): ConversationMessagesState {
    const [messages, setMessages] = useState<ConversationMessage[]>([]);
    const [nextCursor, setNextCursor] = useState<string | null>(null);
    const [loading, setLoading] = useState(true);
    const [loadingMore, setLoadingMore] = useState(false);
    const [loaded, setLoaded] = useState(false);
    const [error, setError] = useState<unknown>(null);
    const [tick, setTick] = useState(0);
    const scope = useRef("");
    const messagesRef = useRef(messages);
    messagesRef.current = messages;
    const nextCursorRef = useRef(nextCursor);
    nextCursorRef.current = nextCursor;
    const loadingMoreRef = useRef(loadingMore);
    loadingMoreRef.current = loadingMore;
    const requestSeq = useRef(0);
    const refreshSeq = useRef(0);
    const reactionSeq = useRef(0);

    useEffect(() => {
        let active = true;
        const current = `${orgId}:${conversationId}`;
        const changed = scope.current !== current;
        if (changed) {
            scope.current = current;
            setMessages([]);
            setNextCursor(null);
            setLoaded(false);
        }
        setLoading(true);
        setError(null);
        const seq = requestSeq.current + 1;
        requestSeq.current = seq;
        void (async () => {
            try {
                let collected: ConversationMessage[] = [];
                let cursor: string | null = null;
                let page = await loadMessages(orgId, conversationId);
                if (!active || requestSeq.current !== seq) return;
                collected = mergeMessages(collected, page.items);
                cursor = page.next_cursor;
                while (cursor !== null && collected.length < MESSAGE_AUTO_LIMIT) {
                    page = await loadMessages(orgId, conversationId, cursor);
                    if (!active || requestSeq.current !== seq) return;
                    collected = mergeMessages(collected, page.items);
                    cursor = page.next_cursor;
                }
                setMessages(collected);
                setNextCursor(cursor);
                setLoaded(true);
                setLoading(false);
            } catch (failure: unknown) {
                if (!active || requestSeq.current !== seq) return;
                setError(failure);
                setLoaded(false);
                setLoading(false);
            }
        })();
        return () => {
            active = false;
        };
    }, [orgId, conversationId, tick]);

    const reload = useCallback(() => setTick((value) => value + 1), []);

    const refresh = useCallback(() => {
        const current = messagesRef.current;
        const after = current[current.length - 1]?.id ?? null;
        if (after === null) {
            setTick((value) => value + 1);
            return;
        }
        const seq = refreshSeq.current + 1;
        refreshSeq.current = seq;
        const scopeKey = `${orgId}:${conversationId}`;
        const request = requestSeq.current;
        void loadMessages(orgId, conversationId, after)
            .then((page) => {
                if (refreshSeq.current !== seq || requestSeq.current !== request) return;
                if (scope.current !== scopeKey) return;
                if (page.items.length === 0) return;
                setMessages((previous) => mergeMessages(previous, page.items));
            })
            .catch(() => undefined);
    }, [orgId, conversationId]);

    const refreshReactions = useCallback(() => {
        const ids = messagesRef.current.map((message) => message.id);
        if (ids.length === 0) return;
        const seq = reactionSeq.current + 1;
        reactionSeq.current = seq;
        const scopeKey = `${orgId}:${conversationId}`;
        const request = requestSeq.current;
        void loadMessageReactions(orgId, conversationId, ids)
            .then((items) => {
                if (reactionSeq.current !== seq || requestSeq.current !== request) return;
                if (scope.current !== scopeKey) return;
                if (items.length === 0) return;
                setMessages((previous) => {
                    let next = previous;
                    for (const item of items) {
                        next = patchMessageReactions(next, item);
                    }
                    return next;
                });
            })
            .catch(() => undefined);
    }, [orgId, conversationId]);

    const loadMore = useCallback(() => {
        const cursor = nextCursorRef.current;
        if (cursor === null || loadingMoreRef.current) return;
        loadingMoreRef.current = true;
        setLoadingMore(true);
        const request = requestSeq.current;
        loadMessages(orgId, conversationId, cursor)
            .then((page) => {
                if (requestSeq.current !== request) return;
                setMessages((previous) => mergeMessages(previous, page.items));
                setNextCursor(page.next_cursor);
                setError(null);
            })
            .catch((failure: unknown) => setError(failure))
            .finally(() => {
                loadingMoreRef.current = false;
                setLoadingMore(false);
            });
    }, [orgId, conversationId]);

    const append = useCallback((message: ConversationMessage) => {
        setMessages((previous) => mergeMessages(previous, [message]));
    }, []);

    const patchReactions = useCallback((patch: MessageReactions) => {
        setMessages((previous) => patchMessageReactions(previous, patch));
    }, []);

    const patchOwnReactions = useCallback(
        (messageId: string, patch: Omit<MessageReactions, "message_id">) => {
            setMessages((previous) =>
                patchMessageReactions(previous, { ...patch, message_id: messageId }),
            );
        },
        [],
    );

    return {
        messages,
        nextCursor,
        loading,
        loadingMore,
        loaded,
        error,
        reload,
        refresh,
        refreshReactions,
        loadMore,
        append,
        patchReactions,
        patchOwnReactions,
    };
}

export function useRunningTurn(
    orgId: string,
    conversationId: string,
    enabled: boolean,
): ConversationTurn | null {
    const [turn, setTurn] = useState<ConversationTurn | null>(null);

    useEffect(() => {
        if (!enabled) {
            setTurn(null);
            return;
        }
        let active = true;
        const load = () => {
            loadTurns(orgId, conversationId)
                .then((page) => {
                    if (!active) return;
                    const next = runningTurn(page.items);
                    setTurn((previous) =>
                        previous?.id === next?.id && previous?.state === next?.state
                            ? previous
                            : next,
                    );
                })
                .catch(() => undefined);
        };
        load();
        const timer = globalThis.setInterval(load, TURN_POLL_MS);
        return () => {
            active = false;
            globalThis.clearInterval(timer);
        };
    }, [orgId, conversationId, enabled]);

    return turn;
}
