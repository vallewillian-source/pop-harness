import {
    createContext,
    useCallback,
    useContext,
    useEffect,
    useMemo,
    useRef,
    useState,
    type ReactNode,
} from "react";
import { platform } from "@console/platform";
import {
    ORG_EVENT_ASSIGNMENT_CHANGED,
    ORG_EVENT_CONVERSATION_UPDATED,
    ORG_EVENT_MESSAGE_CREATED,
    ORG_EVENT_READ_UPDATED,
    type OrgEvent,
} from "@console/api/events";
import {
    LIMIT_UNREAD,
    listConversations,
    loadUnreadPersonalConversationCount,
} from "@console/api/inbox";
import { listInternalConversations, type InternalConversation } from "@console/api/internalChat";
import {
    actorIdForUserId,
    isInternalEvent,
    unreadAfterInternalMessage,
    unreadFromList,
} from "@console/components/internal/internalData";
import { useOrgEvents, type OrgEventsStatus } from "@console/hooks/useOrgEvents";
import { useSession } from "../session";
import { inboxUnreadCount, unreadConversationMap } from "./unread";

export const UNREAD_REFRESH_MS = 200;
export const MAX_QUEUED_INTERNAL_EVENTS = 200;
export const DEFAULT_FOCUS_GRACE_MS = 1000;

export type OrgEventsContextValue = {
    orgId: string;
    events: OrgEvent[];
    status: OrgEventsStatus;
    error: Error | null;
    lastEventId: number | null;
    openGeneration: number;
    reconnect: () => void;
    inboxUnread: number;
    inboxUnreadConversations: Record<string, number>;
    internalUnread: number;
    internalUnreadConversations: Record<string, number>;
    refreshUnread: () => void;
    resetInternalUnread: (conversationId?: string) => void;
};

const OrgEventsContext = createContext<OrgEventsContextValue | null>(null);

export type OrgEventsProviderProps = {
    orgId: string;
    children?: ReactNode;
    focusGraceMs?: number;
};

export function OrgEventsProvider({
    orgId,
    children,
    focusGraceMs = DEFAULT_FOCUS_GRACE_MS,
}: OrgEventsProviderProps) {
    const { session } = useSession();
    const actorId = session?.user?.id ?? null;
    const normalizedSelfId = actorId === null ? null : actorIdForUserId(actorId);
    const selfRef = useRef<string | null>(normalizedSelfId);
    selfRef.current = normalizedSelfId;

    const feed = useOrgEvents(orgId === "" ? null : orgId, {
        actorId,
        loadUnread: false,
    });
    const { events, openGeneration, reconnect, status } = feed;

    const [inboxUnread, setInboxUnread] = useState(0);
    const [inboxMap, setInboxMap] = useState<Record<string, number>>({});
    const [internalMap, setInternalMap] = useState<Record<string, number>>({});
    const [personalUnread, setPersonalUnread] = useState(0);

    const inboxToken = useRef(0);
    const internalToken = useRef(0);
    const personalToken = useRef(0);
    const processedEvent = useRef(0);
    const refreshTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
    const internalBaseline = useRef(0);
    const internalSeqs = useRef<Record<string, number>>({});
    const internalReady = useRef(false);
    const internalQueue = useRef<OrgEvent[]>([]);
    const mountedAt = useRef(Date.now());

    const loadInboxUnread = useCallback(() => {
        if (orgId === "") return;
        const token = inboxToken.current + 1;
        inboxToken.current = token;
        void listConversations(orgId, { unread: true, limit: LIMIT_UNREAD, line: "company" })
            .then((page) => {
                if (inboxToken.current !== token) return;
                const items = Array.isArray(page?.items) ? page.items : [];
                setInboxMap(unreadConversationMap(items));
                setInboxUnread(inboxUnreadCount(items, actorId));
            })
            .catch(() => undefined);
    }, [orgId, actorId]);

    const loadPersonalUnread = useCallback(() => {
        if (orgId === "") return;
        const token = personalToken.current + 1;
        personalToken.current = token;
        void loadUnreadPersonalConversationCount(orgId)
            .then((count) => {
                if (personalToken.current !== token) return;
                setPersonalUnread(count);
            })
            .catch(() => undefined);
    }, [orgId]);

    const scheduleInboxRefresh = useCallback(() => {
        if (refreshTimer.current !== undefined) clearTimeout(refreshTimer.current);
        refreshTimer.current = setTimeout(() => {
            refreshTimer.current = undefined;
            loadInboxUnread();
            loadPersonalUnread();
        }, UNREAD_REFRESH_MS);
    }, [loadInboxUnread, loadPersonalUnread]);

    const applyInternalEvent = useCallback((event: OrgEvent) => {
        if (!isInternalEvent(event)) return;
        if (!internalReady.current) {
            if (internalQueue.current.length < MAX_QUEUED_INTERNAL_EVENTS) {
                internalQueue.current.push(event);
            }
            return;
        }
        const conversationId = event.conversationId;
        if (conversationId === null) return;
        const baseline = internalSeqs.current[conversationId] ?? internalBaseline.current;
        if (event.id <= baseline) return;
        if (event.kind === ORG_EVENT_MESSAGE_CREATED) {
            setInternalMap((previous) =>
                unreadAfterInternalMessage(previous, event, null, selfRef.current),
            );
            return;
        }
        if (event.kind === ORG_EVENT_READ_UPDATED) {
            const reader = event.data["actor_id"];
            if (selfRef.current === null || reader !== selfRef.current) return;
            setInternalMap((previous) => {
                if (previous[conversationId] === undefined) return previous;
                const next = { ...previous };
                delete next[conversationId];
                return next;
            });
        }
    }, []);

    const loadInternalUnread = useCallback(() => {
        if (orgId === "") return;
        const token = internalToken.current + 1;
        internalToken.current = token;
        void listInternalConversations(orgId)
            .then((page) => {
                if (internalToken.current !== token) return;
                const items: InternalConversation[] = Array.isArray(page?.items) ? page.items : [];
                const seqs: Record<string, number> = {};
                let baseline = 0;
                for (const item of items) {
                    const seq = item.event_seq;
                    if (typeof seq !== "number" || !Number.isFinite(seq)) continue;
                    const value = Math.max(0, Math.trunc(seq));
                    seqs[item.id] = value;
                    if (value > baseline) baseline = value;
                }
                internalSeqs.current = seqs;
                internalBaseline.current = baseline;
                internalReady.current = true;
                setInternalMap(unreadFromList(items, null));
                const queued = internalQueue.current;
                internalQueue.current = [];
                for (const event of queued) applyInternalEvent(event);
            })
            .catch(() => {
                if (internalToken.current !== token) return;
                internalReady.current = true;
                const queued = internalQueue.current;
                internalQueue.current = [];
                for (const event of queued) applyInternalEvent(event);
            });
    }, [orgId, applyInternalEvent]);

    useEffect(() => {
        processedEvent.current = 0;
        inboxToken.current += 1;
        internalToken.current += 1;
        personalToken.current += 1;
        internalReady.current = false;
        internalSeqs.current = {};
        internalBaseline.current = 0;
        internalQueue.current = [];
        mountedAt.current = Date.now();
        setInboxUnread(0);
        setInboxMap({});
        setInternalMap({});
        setPersonalUnread(0);
        loadInboxUnread();
        loadInternalUnread();
        loadPersonalUnread();
        return () => {
            inboxToken.current += 1;
            internalToken.current += 1;
            personalToken.current += 1;
            if (refreshTimer.current !== undefined) {
                clearTimeout(refreshTimer.current);
                refreshTimer.current = undefined;
            }
        };
    }, [orgId, actorId, loadInboxUnread, loadInternalUnread, loadPersonalUnread]);

    useEffect(() => {
        const fresh = events.filter((event) => event.id > processedEvent.current);
        if (fresh.length === 0) return;
        processedEvent.current = fresh[fresh.length - 1]?.id ?? processedEvent.current;
        const inboxRelevant = fresh.some(
            (event) =>
                event.kind === ORG_EVENT_MESSAGE_CREATED ||
                event.kind === ORG_EVENT_READ_UPDATED ||
                event.kind === ORG_EVENT_ASSIGNMENT_CHANGED ||
                event.kind === ORG_EVENT_CONVERSATION_UPDATED,
        );
        if (inboxRelevant) scheduleInboxRefresh();
        for (const event of fresh) applyInternalEvent(event);
    }, [events, scheduleInboxRefresh, applyInternalEvent]);

    useEffect(() => {
        if (openGeneration <= 1) return;
        loadInboxUnread();
        loadInternalUnread();
        loadPersonalUnread();
    }, [openGeneration, loadInboxUnread, loadInternalUnread, loadPersonalUnread]);

    useEffect(() => {
        const unsubscribe = platform().appFocus.subscribe(() => {
            if (Date.now() - mountedAt.current < focusGraceMs) return;
            reconnect();
            scheduleInboxRefresh();
            loadInternalUnread();
        });
        return unsubscribe;
    }, [focusGraceMs, reconnect, scheduleInboxRefresh, loadInternalUnread]);

    const refreshUnread = useCallback(() => {
        loadInboxUnread();
        loadInternalUnread();
        loadPersonalUnread();
    }, [loadInboxUnread, loadInternalUnread, loadPersonalUnread]);

    const resetInternalUnread = useCallback((conversationId?: string) => {
        setInternalMap((previous) => {
            if (conversationId === undefined) {
                return Object.keys(previous).length === 0 ? previous : {};
            }
            if (previous[conversationId] === undefined) return previous;
            const next = { ...previous };
            delete next[conversationId];
            return next;
        });
    }, []);

    const internalUnread = useMemo(
        () =>
            Object.values(internalMap).filter((count) => count > 0).length +
            personalUnread,
        [internalMap, personalUnread],
    );

    const value = useMemo<OrgEventsContextValue>(
        () => ({
            orgId,
            events,
            status,
            error: feed.error,
            lastEventId: feed.lastEventId,
            openGeneration,
            reconnect,
            inboxUnread,
            inboxUnreadConversations: inboxMap,
            internalUnread,
            internalUnreadConversations: internalMap,
            refreshUnread,
            resetInternalUnread,
        }),
        [
            orgId,
            events,
            status,
            feed.error,
            feed.lastEventId,
            openGeneration,
            reconnect,
            inboxUnread,
            inboxMap,
            internalUnread,
            internalMap,
            refreshUnread,
            resetInternalUnread,
        ],
    );

    return <OrgEventsContext.Provider value={value}>{children}</OrgEventsContext.Provider>;
}

export function useOrgEventsContext(): OrgEventsContextValue {
    const context = useContext(OrgEventsContext);
    if (context === null) {
        throw new Error("useOrgEventsContext needs OrgEventsProvider");
    }
    return context;
}
