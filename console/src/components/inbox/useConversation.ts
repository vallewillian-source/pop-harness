import { useCallback, useEffect, useRef, useState } from "react";
import {
    loadConversation,
    loadMessages,
    loadTurns,
    type ConversationMessage,
    type ConversationTurn,
} from "../../api/conversation";
import type { InboxConversation } from "../../api/inbox";
import { mergeMessages, runningTurn } from "./conversationData";

export const TURN_POLL_MS = 3000;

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
    error: unknown;
    reload: () => void;
    loadMore: () => void;
    append: (message: ConversationMessage) => void;
};

export function useConversationMessages(
    orgId: string,
    conversationId: string,
    refreshKey: number,
): ConversationMessagesState {
    const [messages, setMessages] = useState<ConversationMessage[]>([]);
    const [nextCursor, setNextCursor] = useState<string | null>(null);
    const [loading, setLoading] = useState(true);
    const [loadingMore, setLoadingMore] = useState(false);
    const [error, setError] = useState<unknown>(null);
    const [tick, setTick] = useState(0);
    const scope = useRef("");

    useEffect(() => {
        let active = true;
        const current = `${orgId}:${conversationId}`;
        const changed = scope.current !== current;
        if (changed) {
            scope.current = current;
            setMessages([]);
            setNextCursor(null);
        }
        setLoading(changed);
        setError(null);
        loadMessages(orgId, conversationId)
            .then((page) => {
                if (!active) return;
                setMessages((previous) => mergeMessages(previous, page.items));
                setNextCursor(page.next_cursor);
                setLoading(false);
            })
            .catch((failure: unknown) => {
                if (!active) return;
                setError(failure);
                setLoading(false);
            });
        return () => {
            active = false;
        };
    }, [orgId, conversationId, refreshKey, tick]);

    const reload = useCallback(() => setTick((value) => value + 1), []);
    const loadMore = useCallback(() => {
        if (nextCursor === null || loadingMore) return;
        setLoadingMore(true);
        loadMessages(orgId, conversationId, nextCursor)
            .then((page) => {
                setMessages((previous) => mergeMessages(previous, page.items));
                setNextCursor(page.next_cursor);
                setError(null);
            })
            .catch((failure: unknown) => setError(failure))
            .finally(() => setLoadingMore(false));
    }, [orgId, conversationId, nextCursor, loadingMore]);
    const append = useCallback((message: ConversationMessage) => {
        setMessages((previous) => mergeMessages(previous, [message]));
    }, []);

    return {
        messages,
        nextCursor,
        loading,
        loadingMore,
        error,
        reload,
        loadMore,
        append,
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
