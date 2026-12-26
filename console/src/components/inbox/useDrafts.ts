import { useCallback, useState, useSyncExternalStore } from "react";
import type { ReplyTarget } from "../../replies/types";

export type StoredDraft = {
    text: string;
    reply: ReplyTarget | null;
};

const EMPTY: StoredDraft = { text: "", reply: null };

const drafts = new Map<string, StoredDraft>();
const listeners = new Set<() => void>();

function subscribe(listener: () => void): () => void {
    listeners.add(listener);
    return () => {
        listeners.delete(listener);
    };
}

function notify(): void {
    for (const listener of Array.from(listeners)) listener();
}

function snapshotFor(key: string): StoredDraft {
    return drafts.get(key) ?? EMPTY;
}

function writeDraft(key: string, next: StoredDraft): void {
    const current = drafts.get(key);
    if (next.text === "" && next.reply === null) {
        if (current === undefined) return;
        drafts.delete(key);
    } else {
        if (
            current !== undefined &&
            current.text === next.text &&
            current.reply === next.reply
        ) {
            return;
        }
        drafts.set(key, next);
    }
    notify();
}

export function draftForKey(key: string): StoredDraft {
    return snapshotFor(key);
}

export function storeDraft(key: string, value: string): void {
    writeDraft(key, { ...snapshotFor(key), text: value });
}

export function storeDraftReply(key: string, reply: ReplyTarget | null): void {
    writeDraft(key, { ...snapshotFor(key), reply });
}

export function clearDraft(key: string): void {
    writeDraft(key, EMPTY);
}

export function clearDraftText(key: string): void {
    writeDraft(key, { ...snapshotFor(key), text: "" });
}

export function clearDraftReply(key: string): void {
    writeDraft(key, { ...snapshotFor(key), reply: null });
}

export function resetDrafts(): void {
    if (drafts.size === 0) return;
    drafts.clear();
    notify();
}

export function useDraft(key: string | null) {
    const [local, setLocal] = useState<StoredDraft>(EMPTY);
    const shared = useSyncExternalStore(
        subscribe,
        () => (key === null ? EMPTY : snapshotFor(key)),
        () => EMPTY,
    );
    const state = key === null ? local : shared;

    const setDraft = useCallback(
        (value: string) => {
            if (key === null) setLocal((previous) => ({ ...previous, text: value }));
            else storeDraft(key, value);
        },
        [key],
    );

    const setReply = useCallback(
        (value: ReplyTarget | null) => {
            if (key === null) setLocal((previous) => ({ ...previous, reply: value }));
            else storeDraftReply(key, value);
        },
        [key],
    );

    const clear = useCallback(() => {
        if (key === null) setLocal(EMPTY);
        else clearDraft(key);
    }, [key]);

    const clearText = useCallback(() => {
        if (key === null) setLocal((previous) => ({ ...previous, text: "" }));
        else clearDraftText(key);
    }, [key]);

    const clearReply = useCallback(() => {
        if (key === null) setLocal((previous) => ({ ...previous, reply: null }));
        else clearDraftReply(key);
    }, [key]);

    return {
        draft: state.text,
        reply: state.reply,
        setDraft,
        setReply,
        clear,
        clearText,
        clearReply,
    };
}

export function useDraftReply(key: string | null) {
    const reply = useSyncExternalStore(
        subscribe,
        () => (key === null ? null : snapshotFor(key).reply),
        () => null,
    );

    const setReply = useCallback(
        (value: ReplyTarget | null) => {
            if (key !== null) storeDraftReply(key, value);
        },
        [key],
    );

    const clearReply = useCallback(() => {
        if (key !== null) clearDraftReply(key);
    }, [key]);

    return { reply, setReply, clearReply };
}
