import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { platform } from "@console/platform";
import {
    ORG_EVENT_ASSIGNMENT_CHANGED,
    ORG_EVENT_CONVERSATION_UPDATED,
    ORG_EVENT_MESSAGE_CREATED,
    ORG_EVENT_MESSAGE_UPDATED,
    ORG_EVENT_READ_UPDATED,
    type OrgEvent,
} from "@console/api/events";
import { listConversations, type InboxConversation } from "@console/api/inbox";
import { isInternalEvent } from "@console/components/internal/internalData";
import { useOrgEventsContext } from "../../../shell";

export const PERSONAL_CONVERSATIONS_LIMIT = 200;
export const PERSONAL_LIST_REFRESH_MS = 200;

const PERSONAL_EVENT_KINDS = new Set<string>([
    ORG_EVENT_MESSAGE_CREATED,
    ORG_EVENT_MESSAGE_UPDATED,
    ORG_EVENT_CONVERSATION_UPDATED,
    ORG_EVENT_READ_UPDATED,
    ORG_EVENT_ASSIGNMENT_CHANGED,
]);

export type PersonalConversationsResult = {
    conversations: InboxConversation[];
    loading: boolean;
    error: unknown;
    reload: () => void;
};

type PersonalConversationsState = {
    orgId: string;
    conversations: InboxConversation[];
    loading: boolean;
    error: unknown;
};

function emptyState(orgId: string): PersonalConversationsState {
    return {
        orgId,
        conversations: [],
        loading: orgId !== "",
        error: null,
    };
}

export function triggersPersonalRefresh(
    event: OrgEvent,
    knownIds: ReadonlySet<string>,
): boolean {
    if (isInternalEvent(event)) return false;
    if (!PERSONAL_EVENT_KINDS.has(event.kind)) return false;
    const conversationId = event.conversationId;
    if (conversationId === null) return false;
    if (
        (event.kind === ORG_EVENT_MESSAGE_UPDATED || event.kind === ORG_EVENT_READ_UPDATED) &&
        !knownIds.has(conversationId)
    ) {
        return false;
    }
    return true;
}

export function usePersonalConversations(orgId: string): PersonalConversationsResult {
    const orgEvents = useOrgEventsContext();
    const [state, setState] = useState<PersonalConversationsState>(() => emptyState(orgId));
    const orgIdRef = useRef(orgId);
    orgIdRef.current = orgId;
    const seqRef = useRef(0);
    const knownIdsRef = useRef<Set<string>>(new Set());
    const readyRef = useRef(false);
    const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
    const processedEventRef = useRef(0);
    const generationRef = useRef(orgEvents.openGeneration);
    const latestGenerationRef = useRef(orgEvents.openGeneration);
    latestGenerationRef.current = orgEvents.openGeneration;
    const mountedRef = useRef(true);

    const clearTimer = useCallback(() => {
        if (timerRef.current === null) return;
        clearTimeout(timerRef.current);
        timerRef.current = null;
    }, []);

    const load = useCallback(async (targetOrg: string, silent: boolean) => {
        if (targetOrg === "") return;
        const seq = seqRef.current + 1;
        seqRef.current = seq;
        if (!silent) {
            setState((previous) => ({
                orgId: targetOrg,
                conversations: previous.orgId === targetOrg ? previous.conversations : [],
                loading: true,
                error: null,
            }));
        }
        try {
            const page = await listConversations(targetOrg, {
                line: "personal",
                line_owner: "me",
                sort: "recent",
                limit: PERSONAL_CONVERSATIONS_LIMIT,
            });
            if (
                !mountedRef.current ||
                orgIdRef.current !== targetOrg ||
                seqRef.current !== seq
            ) {
                return;
            }
            const items = Array.isArray(page?.items) ? page.items : [];
            knownIdsRef.current = new Set(items.map((item) => item.id));
            readyRef.current = true;
            setState({
                orgId: targetOrg,
                conversations: items,
                loading: false,
                error: null,
            });
        } catch (failure: unknown) {
            if (
                !mountedRef.current ||
                orgIdRef.current !== targetOrg ||
                seqRef.current !== seq
            ) {
                return;
            }
            readyRef.current = true;
            setState((previous) =>
                previous.orgId === targetOrg
                    ? { ...previous, loading: false, error: failure }
                    : previous,
            );
        }
    }, []);

    const scheduleRefresh = useCallback(() => {
        if (orgIdRef.current === "") return;
        clearTimer();
        timerRef.current = setTimeout(() => {
            timerRef.current = null;
            if (!mountedRef.current) return;
            const targetOrg = orgIdRef.current;
            if (targetOrg === "") return;
            void load(targetOrg, true);
        }, PERSONAL_LIST_REFRESH_MS);
    }, [clearTimer, load]);

    const reload = useCallback(() => {
        clearTimer();
        const targetOrg = orgIdRef.current;
        if (targetOrg === "") return;
        void load(targetOrg, false);
    }, [clearTimer, load]);

    useEffect(() => {
        mountedRef.current = true;
        return () => {
            mountedRef.current = false;
            seqRef.current += 1;
            clearTimer();
        };
    }, [clearTimer]);

    useEffect(() => {
        seqRef.current += 1;
        knownIdsRef.current = new Set();
        readyRef.current = false;
        processedEventRef.current = 0;
        generationRef.current = latestGenerationRef.current;
        clearTimer();
        setState(emptyState(orgId));
        if (orgId !== "") void load(orgId, false);
    }, [orgId, clearTimer, load]);

    useEffect(() => {
        const events = orgEvents.events;
        if (events.length === 0) {
            processedEventRef.current = 0;
            return;
        }
        let maxId = processedEventRef.current;
        const fresh: OrgEvent[] = [];
        for (const event of events) {
            if (event.id <= processedEventRef.current) continue;
            fresh.push(event);
            if (event.id > maxId) maxId = event.id;
        }
        if (fresh.length === 0) return;
        processedEventRef.current = maxId;
        if (!readyRef.current || orgIdRef.current === "") return;
        if (fresh.some((event) => triggersPersonalRefresh(event, knownIdsRef.current))) {
            scheduleRefresh();
        }
    }, [orgEvents.events, scheduleRefresh]);

    useEffect(() => {
        if (orgEvents.openGeneration === generationRef.current) return;
        generationRef.current = orgEvents.openGeneration;
        if (!readyRef.current) return;
        scheduleRefresh();
    }, [orgEvents.openGeneration, scheduleRefresh]);

    useEffect(() => {
        if (orgId === "") return;
        const unsubscribe = platform().appFocus.subscribe(() => {
            if (!mountedRef.current) return;
            scheduleRefresh();
        });
        return unsubscribe;
    }, [orgId, scheduleRefresh]);

    const current = state.orgId === orgId ? state : emptyState(orgId);
    return useMemo(
        () => ({
            conversations: current.conversations,
            loading: current.loading,
            error: current.error,
            reload,
        }),
        [current.conversations, current.loading, current.error, reload],
    );
}
