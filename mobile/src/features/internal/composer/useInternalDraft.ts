import { useCallback, useEffect, useRef, useState } from "react";
import type { ReplyTarget } from "@console/replies/types";
import {
    clearComposerDraft,
    composerDraftForKey,
    storeComposerDraft,
    type ComposerDraft,
} from "../../conversation/composer/composerState";

export function internalDraftKey(conversationId: string | null): string {
    if (conversationId === null || conversationId === "") return "";
    return `internal:${conversationId}`;
}

const EMPTY_DRAFT: ComposerDraft = { text: "", reply: null };

export type InternalDraftState = {
    text: string;
    reply: ReplyTarget | null;
    replyFocusRequest: number;
    setText: (value: string) => void;
    setReply: (target: ReplyTarget | null) => void;
    clearReply: () => void;
    consumeReply: (messageId: string) => void;
    clearTextIfMatches: (sentText: string) => void;
    clear: () => void;
};

export function useInternalDraft(conversationId: string | null): InternalDraftState {
    const key = internalDraftKey(conversationId);
    const [draft, setDraft] = useState<ComposerDraft>(() => {
        const stored = composerDraftForKey(key);
        return { text: stored.text, reply: stored.reply };
    });
    const [replyFocusRequest, setReplyFocusRequest] = useState(0);
    const keyRef = useRef(key);
    keyRef.current = key;
    const loadedKeyRef = useRef(key);
    const draftRef = useRef(draft);
    draftRef.current = draft;

    useEffect(() => {
        const switched = loadedKeyRef.current !== key;
        loadedKeyRef.current = key;
        const stored = composerDraftForKey(key);
        setDraft({ text: stored.text, reply: stored.reply });
        if (switched && stored.reply !== null) {
            setReplyFocusRequest((current) => current + 1);
        }
    }, [key]);

    const update = useCallback((updater: (current: ComposerDraft) => ComposerDraft) => {
        setDraft((current) => {
            const next = updater(current);
            storeComposerDraft(keyRef.current, next);
            draftRef.current = next;
            return next;
        });
    }, []);

    const setText = useCallback(
        (value: string) => {
            update((current) => ({ ...current, text: value }));
        },
        [update],
    );

    const setReply = useCallback(
        (target: ReplyTarget | null) => {
            if (target !== null) setReplyFocusRequest((current) => current + 1);
            update((current) => ({ ...current, reply: target }));
        },
        [update],
    );

    const clearReply = useCallback(() => {
        update((current) => ({ ...current, reply: null }));
    }, [update]);

    const consumeReply = useCallback(
        (messageId: string) => {
            update((current) =>
                current.reply !== null && current.reply.message_id === messageId
                    ? { ...current, reply: null }
                    : current,
            );
        },
        [update],
    );

    const clearTextIfMatches = useCallback(
        (sentText: string) => {
            if ((draftRef.current.text ?? "").trim() !== sentText.trim()) return;
            update((current) =>
                current.text.trim() === sentText.trim() ? { ...current, text: "" } : current,
            );
        },
        [update],
    );

    const clear = useCallback(() => {
        clearComposerDraft(keyRef.current);
        const next = { ...EMPTY_DRAFT };
        draftRef.current = next;
        setDraft(next);
    }, []);

    return {
        text: draft.text,
        reply: draft.reply,
        replyFocusRequest,
        setText,
        setReply,
        clearReply,
        consumeReply,
        clearTextIfMatches,
        clear,
    };
}
