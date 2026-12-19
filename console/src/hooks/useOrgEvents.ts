import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
    ORG_EVENT_MESSAGE_CREATED,
    ORG_EVENT_READ_UPDATED,
    reconnectOrgEventStream,
    subscribeOrgEventStream,
    type OrgEvent,
    type StreamDelay,
} from "../api/events";
import { loadUnreadCounts } from "../api/inbox";

export const MAX_KEPT_EVENTS = 200;

export type OrgEventsStatus = "idle" | "connecting" | "open" | "retrying" | "failed";

export type UseOrgEventsOptions = {
    actorId?: string | null;
    initialUnread?: Record<string, number>;
    loadUnread?: boolean;
    eventLimit?: number;
    maxDelayMs?: number;
    delay?: StreamDelay;
    onEvent?: (event: OrgEvent) => void;
};

export type OrgEventsSnapshot = {
    events: OrgEvent[];
    lastEventId: number | null;
    unread: Record<string, number>;
    unreadTotal: number;
    status: OrgEventsStatus;
    error: Error | null;
    openGeneration: number;
    reconnect: () => void;
    resetUnread: (conversationId?: string) => void;
    seedUnread: (counts: Record<string, number>) => void;
};

type State = {
    org: string | null;
    events: OrgEvent[];
    lastEventId: number | null;
    unread: Record<string, number>;
    status: OrgEventsStatus;
    error: Error | null;
    openGeneration: number;
};

export function unreadAfterEvent(
    unread: Record<string, number>,
    event: OrgEvent,
    actorId: string | null = null,
): Record<string, number> {
    const conversation = event.conversationId;
    if (conversation === null) return unread;

    if (event.kind === ORG_EVENT_MESSAGE_CREATED) {
        if (event.data["direction"] !== "in") return unread;
        return { ...unread, [conversation]: (unread[conversation] ?? 0) + 1 };
    }

    if (event.kind === ORG_EVENT_READ_UPDATED) {
        const reader = event.data["actor_id"];
        if (actorId !== null && typeof reader === "string" && reader !== actorId) return unread;
        if (unread[conversation] === undefined) return unread;
        const next = { ...unread };
        delete next[conversation];
        return next;
    }

    return unread;
}

function emptyState(org: string | null, unread: Record<string, number>): State {
    return {
        org: org,
        events: [],
        lastEventId: null,
        unread: { ...unread },
        status: org === null ? "idle" : "connecting",
        error: null,
        openGeneration: 0,
    };
}

function mergeUnread(
    current: Record<string, number>,
    incoming: Record<string, number>,
): Record<string, number> {
    const merged = { ...current };
    for (const [conversation, count] of Object.entries(incoming)) {
        const value = Number.isFinite(count) ? Math.max(0, count) : 0;
        merged[conversation] = Math.max(merged[conversation] ?? 0, value);
    }
    return merged;
}

function failureOf(value: unknown): Error {
    return value instanceof Error ? value : new Error(String(value));
}

export function useOrgEvents(
    org: string | null | undefined,
    options: UseOrgEventsOptions = {},
): OrgEventsSnapshot {
    const settings = useRef(options);
    settings.current = options;
    const chosenOrg = org ?? null;
    const orgRef = useRef(chosenOrg);
    orgRef.current = chosenOrg;

    const [state, setState] = useState<State>(() =>
        emptyState(chosenOrg, options.initialUnread ?? {}),
    );

    useEffect(() => {
        const chosen = org ?? null;
        const initial = settings.current.initialUnread ?? {};
        setState((previous) =>
            previous.org === chosen ? previous : emptyState(chosen, initial),
        );
        if (chosen === null) return;

        const unreadController = new AbortController();
        const limit = Math.max(1, settings.current.eventLimit ?? MAX_KEPT_EVENTS);
        const scoped = (change: (previous: State) => State) => {
            setState((previous) => (previous.org === chosen ? change(previous) : previous));
        };

        if (settings.current.loadUnread !== false) {
            void loadUnreadCounts(chosen)
                .then((counts) => {
                    if (unreadController.signal.aborted) return;
                    scoped((previous) => ({
                        ...previous,
                        unread: mergeUnread(previous.unread, counts),
                    }));
                })
                .catch(() => undefined);
        }

        const unsubscribe = subscribeOrgEventStream(chosen, {
            maxDelayMs: settings.current.maxDelayMs,
            delay: settings.current.delay,
            onOpen: () => {
                scoped((previous) => ({
                    ...previous,
                    status: "open",
                    error: null,
                    openGeneration: previous.openGeneration + 1,
                }));
            },
            onRetry: (info) => {
                scoped((previous) => ({
                    ...previous,
                    status: "retrying",
                    error: info.error === null ? previous.error : failureOf(info.error),
                }));
            },
            onEvent: (event) => {
                scoped((previous) => ({
                    ...previous,
                    events: [...previous.events, event].slice(-limit),
                    lastEventId:
                        previous.lastEventId === null
                            ? event.id
                            : Math.max(previous.lastEventId, event.id),
                    unread: unreadAfterEvent(
                        previous.unread,
                        event,
                        settings.current.actorId ?? null,
                    ),
                }));
                settings.current.onEvent?.(event);
            },
            onFailure: (failure) => {
                scoped((previous) => ({
                    ...previous,
                    status: "failed",
                    error: failure,
                }));
            },
        });

        return () => {
            unreadController.abort();
            unsubscribe();
        };
    }, [org]);

    const reconnect = useCallback(() => {
        const chosen = orgRef.current;
        if (chosen === null) return;
        reconnectOrgEventStream(chosen);
    }, []);

    const resetUnread = useCallback((conversationId?: string) => {
        setState((previous) => {
            if (conversationId === undefined) {
                if (Object.keys(previous.unread).length === 0) return previous;
                return { ...previous, unread: {} };
            }
            if (previous.unread[conversationId] === undefined) return previous;
            const next = { ...previous.unread };
            delete next[conversationId];
            return { ...previous, unread: next };
        });
    }, []);

    const seedUnread = useCallback((counts: Record<string, number>) => {
        setState((previous) => ({
            ...previous,
            unread: mergeUnread(previous.unread, counts),
        }));
    }, []);

    const visible = state.org === (org ?? null) ? state : emptyState(org ?? null, {});

    const unreadTotal = useMemo(
        () => Object.values(visible.unread).reduce((total, count) => total + count, 0),
        [visible.unread],
    );

    return {
        events: visible.events,
        lastEventId: visible.lastEventId,
        unread: visible.unread,
        unreadTotal: unreadTotal,
        status: visible.status,
        error: visible.error,
        openGeneration: visible.openGeneration,
        reconnect: reconnect,
        resetUnread: resetUnread,
        seedUnread: seedUnread,
    };
}
