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
import { useMatch, useNavigate, useParams } from "react-router-dom";
import {
    ORG_EVENT_ASSIGNMENT_CHANGED,
    ORG_EVENT_CONVERSATION_UPDATED,
    ORG_EVENT_MESSAGE_CREATED,
    ORG_EVENT_MESSAGE_UPDATED,
    ORG_EVENT_READ_UPDATED,
    parseMessageUpdatedEvent,
    type OrgEvent,
} from "../../api/events";
import {
    addInternalParticipants,
    createInternalConversation,
    leaveInternalConversation,
    listInternalConversations,
    listInternalMessages,
    listOrganizationMembers,
    markInternalRead,
    removeInternalParticipant,
    sendInternalMessage,
    type InternalConversation,
    type InternalMemberGroup,
    type InternalMessage,
} from "../../api/internalChat";
import { listConversations, type InboxConversation } from "../../api/inbox";
import { isReplyTargetNotFoundError, type ReplySendOutcome } from "../../api/conversation";
import { listStructure } from "../../api/structure";
import { useOrgEvents } from "../../hooks/useOrgEvents";
import { useI18n } from "../../i18n";
import { useSession } from "../../session/Session";
import { MESSAGE_AUTO_LIMIT } from "./useConversation";
import {
    actorIdForUserId,
    actorLabel,
    conversationTitle,
    isGroup,
    isInternalEvent,
    lastActivityAt,
    mergeMessages,
    mergePreviews,
    namesFromConversations,
    namesFromMembers,
    namesFromMessages,
    participantChange,
    participantIds,
    previewFromMessages,
    previewsFromConversations,
    systemEventsFor,
    unreadAfterInternalMessage,
    unreadFromList,
    type InternalNames,
    type InternalPreview,
    type InternalSystemEvent,
} from "../internal/internalData";
import type { NewInternalConversationInput } from "./InternalNewConversationModal";
import { useInternalReadMarker } from "./useReadMarker";

const MANAGER_ROLES = new Set(["manager", "admin", "owner"]);

export const INTERNAL_LIST_REFRESH_MS = 500;

export const PERSONAL_LIST_REFRESH_MS = 200;

const PERSONAL_CONVERSATIONS_LIMIT = 200;

const MAX_QUEUED_EVENTS = 200;

const PERSONAL_EVENT_KINDS = new Set<string>([
    ORG_EVENT_MESSAGE_CREATED,
    ORG_EVENT_MESSAGE_UPDATED,
    ORG_EVENT_CONVERSATION_UPDATED,
    ORG_EVENT_READ_UPDATED,
    ORG_EVENT_ASSIGNMENT_CHANGED,
]);

function sortConversations(items: InternalConversation[]): InternalConversation[] {
    return [...items].sort((left, right) => lastActivityAt(right) - lastActivityAt(left));
}

function flattenActors(groups: InternalMemberGroup[]): string[] {
    const actors: string[] = [];
    for (const group of groups) {
        for (const actor of group.actor_ids ?? []) {
            if (actor !== "" && !actors.includes(actor)) actors.push(actor);
        }
    }
    return actors;
}

export type InternalInboxContextValue = {
    active: boolean;
    orgId: string;
    listPath: string;
    selfId: string | null;
    selfName: string;
    canWrite: boolean;
    manager: boolean;
    conversations: InternalConversation[];
    conversationsCount: number;
    personalConversations: InboxConversation[];
    listLoading: boolean;
    listError: unknown;
    reloadList: () => void;
    names: InternalNames;
    previews: Record<string, InternalPreview>;
    pending: Record<string, boolean>;
    unread: Record<string, number>;
    systemEvents: Record<string, InternalSystemEvent[]>;
    memberDepartments: Record<string, string>;
    departmentNames: Record<string, string>;
    selectedId: string | null;
    selected: InternalConversation | null;
    messages: InternalMessage[];
    messagesLoading: boolean;
    messagesFailed: boolean;
    reloadMessages: () => void;
    sending: boolean;
    sendError: string | null;
    send: (text: string, replyToMessageId?: string) => Promise<ReplySendOutcome>;
    markingRead: boolean;
    readError: string | null;
    markRead: () => void;
    drawerOpen: boolean;
    setDrawerOpen: (open: boolean) => void;
    participantsBusy: boolean;
    participantsError: string | null;
    candidates: string[];
    addParticipant: (actorId: string) => void;
    removeParticipant: (actorId: string) => void;
    leave: () => void;
    newOpen: boolean;
    setNewOpen: (open: boolean) => void;
    creating: boolean;
    createError: string | null;
    newCandidates: string[];
    startConversation: (input: NewInternalConversationInput) => void;
    feedStatus: "idle" | "connecting" | "open" | "retrying" | "failed";
    reconnectFeed: () => void;
    conversationTitleOf: (conversation: InternalConversation) => string;
};

const InternalInboxContext = createContext<InternalInboxContextValue | null>(null);

export function useInternalInboxOptional(): InternalInboxContextValue | null {
    return useContext(InternalInboxContext);
}

export function useInternalInbox(): InternalInboxContextValue {
    const context = useInternalInboxOptional();
    if (context === null) {
        throw new Error("useInternalInbox must be used inside InternalInboxProvider");
    }
    return context;
}

export function InternalInboxProvider({ children }: { children: ReactNode }) {
    const { orgId = "" } = useParams();
    const navigate = useNavigate();
    const { translate: t } = useI18n();
    const { session, canWrite } = useSession();
    const internalMatch = useMatch("/orgs/:orgId/inbox/internal/*");
    const active = internalMatch !== null;
    const conversationMatch = useMatch("/orgs/:orgId/inbox/internal/:conversationId");
    const selectedId = conversationMatch?.params.conversationId ?? null;

    const sessionUserId = session?.user?.id ?? null;
    const normalizedSelfId = sessionUserId === null ? "" : actorIdForUserId(sessionUserId);
    const selfId = normalizedSelfId === "" ? null : normalizedSelfId;
    const selfName =
        session?.user?.display_name?.trim() || session?.user?.email?.trim() || "";
    const manager = session?.kind === "token" || MANAGER_ROLES.has(session?.role ?? "");
    const listPath = `/orgs/${encodeURIComponent(orgId)}/inbox/internal`;

    const [conversations, setConversations] = useState<InternalConversation[]>([]);
    const [personalConversations, setPersonalConversations] = useState<InboxConversation[]>([]);
    const [listLoading, setListLoading] = useState(true);
    const [personalLoading, setPersonalLoading] = useState(true);
    const [listError, setListError] = useState<unknown>(null);
    const [listToken, setListToken] = useState(0);
    const [memberGroups, setMemberGroups] = useState<InternalMemberGroup[]>([]);
    const [departmentNames, setDepartmentNames] = useState<Record<string, string>>({});
    const [messageNames, setMessageNames] = useState<InternalNames>({});
    const [threadPreviews, setThreadPreviews] = useState<Record<string, InternalPreview>>({});
    const [pending, setPending] = useState<Record<string, boolean>>({});
    const [unread, setUnread] = useState<Record<string, number>>({});
    const [systemEvents, setSystemEvents] = useState<Record<string, InternalSystemEvent[]>>({});

    const [messages, setMessages] = useState<InternalMessage[]>([]);
    const [messagesLoading, setMessagesLoading] = useState(false);
    const [messagesFailed, setMessagesFailed] = useState(false);
    const [messagesLoaded, setMessagesLoaded] = useState(false);
    const [messagesToken, setMessagesToken] = useState(0);
    const [sending, setSending] = useState(false);
    const [sendError, setSendError] = useState<string | null>(null);
    const [markingRead, setMarkingRead] = useState(false);
    const [readError, setReadError] = useState<string | null>(null);

    const [drawerOpen, setDrawerOpen] = useState(false);
    const [participantsBusy, setParticipantsBusy] = useState(false);
    const [participantsError, setParticipantsError] = useState<string | null>(null);
    const [newOpen, setNewOpen] = useState(false);
    const [creating, setCreating] = useState(false);
    const [createError, setCreateError] = useState<string | null>(null);

    const selected = conversations.find((conversation) => conversation.id === selectedId) ?? null;
    const selectedIdRef = useRef<string | null>(selectedId);
    selectedIdRef.current = selectedId;
    const conversationsRef = useRef(conversations);
    conversationsRef.current = conversations;
    const messagesRef = useRef<InternalMessage[]>([]);
    const messagesScopeRef = useRef("");
    const messagesSeqRef = useRef(0);
    const messagesInitialLoadingRef = useRef(false);
    const queuedMessagesRefreshRef = useRef<{
        id: string;
        mode: "merge" | "after";
    } | null>(null);
    const loadMessagesRef = useRef<
        (id: string, mode: "replace" | "merge" | "after") => Promise<void>
    >(async () => undefined);
    const commitMessages = useCallback(
        (
            next: InternalMessage[] | ((previous: InternalMessage[]) => InternalMessage[]),
        ) => {
            const value =
                typeof next === "function" ? next(messagesRef.current) : next;
            messagesRef.current = value;
            setMessages(value);
        },
        [],
    );

    const newestMessageId =
        messages.length === 0 ? null : (messages[messages.length - 1]?.id ?? null);
    useInternalReadMarker({
        orgId,
        conversationId: selectedId,
        targetId: newestMessageId,
        ready: messagesLoaded && !messagesLoading && !messagesFailed,
        enabled: active && selectedId !== null && selected !== null,
        onMarked: () => {
            if (selectedId === null) return;
            setUnread((previous) => {
                if (previous[selectedId] === undefined) return previous;
                const next = { ...previous };
                delete next[selectedId];
                return next;
            });
            setPending((previous) => {
                if (previous[selectedId] === undefined) return previous;
                const next = { ...previous };
                delete next[selectedId];
                return next;
            });
        },
    });

    const baselineReadyRef = useRef(false);
    const baselineSeqRef = useRef(0);
    const conversationSeqRef = useRef<Record<string, number>>({});
    const queuedEventsRef = useRef<OrgEvent[]>([]);
    const applyEventRef = useRef<(event: OrgEvent) => void>(() => undefined);
    const refreshTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
    const personalRefreshTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
    const personalIdsRef = useRef<Set<string>>(new Set());
    const personalSeqRef = useRef(0);
    const orgIdRef = useRef(orgId);
    orgIdRef.current = orgId;

    const sessionNames = useMemo<InternalNames>(() => {
        if (selfId === null || selfName === "") return {};
        return { [selfId]: selfName };
    }, [selfId, selfName]);
    const memberNames = useMemo(() => namesFromMembers(memberGroups), [memberGroups]);
    const conversationNames = useMemo(
        () => namesFromConversations(conversations),
        [conversations],
    );
    const names = useMemo<InternalNames>(
        () => ({ ...messageNames, ...sessionNames, ...memberNames, ...conversationNames }),
        [messageNames, sessionNames, memberNames, conversationNames],
    );

    const listPreviews = useMemo(
        () => previewsFromConversations(conversations),
        [conversations],
    );
    const previews = useMemo(
        () => mergePreviews(listPreviews, threadPreviews),
        [listPreviews, threadPreviews],
    );

    const clearRefreshTimer = useCallback(() => {
        if (refreshTimerRef.current === null) return;
        clearTimeout(refreshTimerRef.current);
        refreshTimerRef.current = null;
    }, []);

    const clearPersonalRefreshTimer = useCallback(() => {
        if (personalRefreshTimerRef.current === null) return;
        clearTimeout(personalRefreshTimerRef.current);
        personalRefreshTimerRef.current = null;
    }, []);

    useEffect(() => clearRefreshTimer, [clearRefreshTimer]);

    useEffect(() => clearPersonalRefreshTimer, [clearPersonalRefreshTimer]);

    const loadConversations = useCallback(
        async (silent: boolean) => {
            if (!silent) {
                setListLoading(true);
                setListError(null);
            }
            try {
                const page = await listInternalConversations(orgId);
                if (orgIdRef.current !== orgId) return;
                setConversations(sortConversations(page.items));
                const nextSeq: Record<string, number> = { ...conversationSeqRef.current };
                let maxSeq = baselineSeqRef.current;
                for (const item of page.items) {
                    const seq = item.event_seq;
                    if (typeof seq !== "number" || !Number.isFinite(seq)) continue;
                    const value = Math.max(0, Math.trunc(seq));
                    nextSeq[item.id] = Math.max(nextSeq[item.id] ?? 0, value);
                    maxSeq = Math.max(maxSeq, value);
                }
                conversationSeqRef.current = nextSeq;
                baselineSeqRef.current = maxSeq;
                baselineReadyRef.current = true;
                if (!silent) setUnread(unreadFromList(page.items, selectedIdRef.current));
                const queued = queuedEventsRef.current;
                queuedEventsRef.current = [];
                for (const event of queued) applyEventRef.current(event);
                if (!silent) setListError(null);
            } catch (failure: unknown) {
                if (!silent) {
                    setConversations([]);
                    setListError(failure);
                }
            } finally {
                if (!silent) setListLoading(false);
            }
        },
        [orgId],
    );

    const loadPersonal = useCallback(
        async (silent: boolean) => {
            if (!silent) setPersonalLoading(true);
            const seq = personalSeqRef.current + 1;
            personalSeqRef.current = seq;
            try {
                const page = await listConversations(orgId, {
                    line: "personal",
                    line_owner: "me",
                    sort: "recent",
                    limit: PERSONAL_CONVERSATIONS_LIMIT,
                });
                if (orgIdRef.current !== orgId || personalSeqRef.current !== seq) return;
                personalIdsRef.current = new Set(page.items.map((item) => item.id));
                setPersonalConversations(page.items);
            } catch {
                if (orgIdRef.current !== orgId || personalSeqRef.current !== seq) return;
                if (!silent) {
                    personalIdsRef.current = new Set();
                    setPersonalConversations([]);
                }
            } finally {
                if (!silent && orgIdRef.current === orgId) setPersonalLoading(false);
            }
        },
        [orgId],
    );

    const scheduleListRefresh = useCallback(() => {
        clearRefreshTimer();
        refreshTimerRef.current = setTimeout(() => {
            refreshTimerRef.current = null;
            void loadConversations(true);
        }, INTERNAL_LIST_REFRESH_MS);
    }, [clearRefreshTimer, loadConversations]);

    const schedulePersonalRefresh = useCallback(() => {
        clearPersonalRefreshTimer();
        personalRefreshTimerRef.current = setTimeout(() => {
            personalRefreshTimerRef.current = null;
            void loadPersonal(true);
        }, PERSONAL_LIST_REFRESH_MS);
    }, [clearPersonalRefreshTimer, loadPersonal]);

    useEffect(() => {
        baselineReadyRef.current = false;
        baselineSeqRef.current = 0;
        conversationSeqRef.current = {};
        queuedEventsRef.current = [];
        personalIdsRef.current = new Set();
        personalSeqRef.current += 1;
        setMessageNames({});
        setThreadPreviews({});
        setPending({});
        setUnread({});
        setSystemEvents({});
        setPersonalConversations([]);
    }, [orgId]);

    useEffect(() => {
        if (!active) return;
        void loadConversations(false);
        void loadPersonal(false);
    }, [active, loadConversations, loadPersonal, listToken]);

    useEffect(() => {
        if (!active) return;
        let current = true;
        listOrganizationMembers(orgId)
            .then((groups) => {
                if (current) setMemberGroups(groups);
            })
            .catch(() => undefined);
        listStructure("department", orgId)
            .then((items) => {
                if (!current) return;
                const map: Record<string, string> = {};
                for (const department of items) map[department.id] = department.name;
                setDepartmentNames(map);
            })
            .catch(() => undefined);
        return () => {
            current = false;
        };
    }, [active, orgId]);

    const loadMessages = useCallback(
        async (id: string, mode: "replace" | "merge" | "after"): Promise<void> => {
            if (mode !== "replace") {
                if (messagesInitialLoadingRef.current && messagesScopeRef.current === id) {
                    const queued = queuedMessagesRefreshRef.current;
                    queuedMessagesRefreshRef.current = {
                        id,
                        mode:
                            queued?.id === id && queued.mode === "merge"
                                ? "merge"
                                : mode === "merge"
                                  ? "merge"
                                  : "after",
                    };
                    return;
                }
                if (messagesScopeRef.current !== id) return;
            }
            const seq = messagesSeqRef.current + 1;
            messagesSeqRef.current = seq;
            const orgAtStart = orgId;
            if (mode === "replace") {
                messagesScopeRef.current = id;
                messagesInitialLoadingRef.current = true;
                queuedMessagesRefreshRef.current = null;
                commitMessages([]);
                setMessagesLoading(true);
                setMessagesFailed(false);
                setMessagesLoaded(false);
            }
            try {
                if (mode === "after" && messagesRef.current.length > 0) {
                    const last = messagesRef.current[messagesRef.current.length - 1];
                    if (last !== undefined) {
                        let collected: InternalMessage[] = [];
                        let cursor: string | null = last.id;
                        for (;;) {
                            const page = await listInternalMessages(orgAtStart, id, cursor);
                            if (
                                selectedIdRef.current !== id ||
                                messagesSeqRef.current !== seq
                            ) {
                                return;
                            }
                            collected = mergeMessages(collected, page.items);
                            cursor = page.next_cursor;
                            if (cursor === null) break;
                        }
                        if (selectedIdRef.current !== id || messagesSeqRef.current !== seq) {
                            return;
                        }
                        if (collected.length > 0) {
                            commitMessages((previous) => mergeMessages(previous, collected));
                            setMessageNames((previous) =>
                                namesFromMessages(previous, collected),
                            );
                            const preview = previewFromMessages(messagesRef.current);
                            if (preview !== null) {
                                setThreadPreviews((previous) => ({
                                    ...previous,
                                    [id]: preview,
                                }));
                            }
                        }
                        setMessagesLoaded(true);
                        setMessagesFailed(false);
                        setPending((previous) => {
                            if (previous[id] === undefined) return previous;
                            const next = { ...previous };
                            delete next[id];
                            return next;
                        });
                        return;
                    }
                }
                let collected: InternalMessage[] = [];
                let cursor: string | null = null;
                let page = await listInternalMessages(orgAtStart, id, cursor);
                if (selectedIdRef.current !== id || messagesSeqRef.current !== seq) return;
                collected = mergeMessages(collected, page.items);
                cursor = page.next_cursor;
                while (cursor !== null && collected.length < MESSAGE_AUTO_LIMIT) {
                    page = await listInternalMessages(orgAtStart, id, cursor);
                    if (selectedIdRef.current !== id || messagesSeqRef.current !== seq) {
                        return;
                    }
                    collected = mergeMessages(collected, page.items);
                    cursor = page.next_cursor;
                }
                if (selectedIdRef.current !== id || messagesSeqRef.current !== seq) return;
                if (mode === "replace") {
                    commitMessages(collected);
                } else {
                    commitMessages((previous) => mergeMessages(previous, collected));
                }
                setMessagesLoaded(true);
                setMessageNames((previous) => namesFromMessages(previous, collected));
                const preview = previewFromMessages(collected);
                if (preview !== null) {
                    setThreadPreviews((previous) => ({ ...previous, [id]: preview }));
                }
                setPending((previous) => {
                    if (previous[id] === undefined) return previous;
                    const next = { ...previous };
                    delete next[id];
                    return next;
                });
                setMessagesFailed(false);
            } catch {
                if (selectedIdRef.current !== id || messagesSeqRef.current !== seq) return;
                if (mode === "replace") {
                    commitMessages([]);
                    setMessagesFailed(true);
                    setMessagesLoaded(false);
                }
            } finally {
                if (mode === "replace" && messagesSeqRef.current === seq) {
                    messagesInitialLoadingRef.current = false;
                    if (selectedIdRef.current === id) setMessagesLoading(false);
                    const queued = queuedMessagesRefreshRef.current;
                    queuedMessagesRefreshRef.current = null;
                    if (queued !== null && queued.id === id) {
                        void loadMessagesRef.current(id, queued.mode);
                    }
                }
            }
        },
        [commitMessages, orgId],
    );
    loadMessagesRef.current = loadMessages;

    useEffect(() => {
        if (!active) return;
        if (selectedId === null) {
            messagesSeqRef.current += 1;
            messagesScopeRef.current = "";
            messagesInitialLoadingRef.current = false;
            queuedMessagesRefreshRef.current = null;
            commitMessages([]);
            setMessagesFailed(false);
            setMessagesLoaded(false);
            setMessagesLoading(false);
            setSendError(null);
            setReadError(null);
            return;
        }
        setMessagesLoaded(false);
        setUnread((previous) => {
            if (previous[selectedId] === undefined) return previous;
            const next = { ...previous };
            delete next[selectedId];
            return next;
        });
        setSendError(null);
        setReadError(null);
        void loadMessages(selectedId, "replace");
    }, [active, selectedId, loadMessages, messagesToken, commitMessages]);

    const appendSystemEvents = useCallback((id: string, events: InternalSystemEvent[]) => {
        if (events.length === 0) return;
        setSystemEvents((current) => {
            const known = current[id] ?? [];
            const fresh = events.filter(
                (event) =>
                    !known.some(
                        (item) =>
                            item.kind === event.kind &&
                            item.actorId === event.actorId &&
                            item.memberId === event.memberId,
                    ),
            );
            if (fresh.length === 0) return current;
            return { ...current, [id]: [...known, ...fresh] };
        });
    }, []);

    const learnAuthorName = (event: OrgEvent) => {
        const author = typeof event.data["author_id"] === "string" ? event.data["author_id"] : null;
        const authorName =
            typeof event.data["author_name"] === "string" ? event.data["author_name"] : null;
        if (author === null || authorName === null) return;
        const name = authorName.trim();
        if (name === "") return;
        setMessageNames((previous) =>
            previous[author] === name ? previous : { ...previous, [author]: name },
        );
    };

    const applyInternalEvent = (event: OrgEvent) => {
        const id = event.conversationId;
        if (id === null) return;
        const baseline = conversationSeqRef.current[id] ?? baselineSeqRef.current;
        if (event.id <= baseline) {
            if (event.kind === ORG_EVENT_MESSAGE_CREATED) learnAuthorName(event);
            return;
        }

        if (event.kind === ORG_EVENT_MESSAGE_CREATED) {
            learnAuthorName(event);
            setUnread((previous) =>
                unreadAfterInternalMessage(previous, event, selectedIdRef.current, selfId),
            );
            if (selectedIdRef.current === id) {
                void loadMessages(id, "after");
            } else {
                setPending((previous) => (previous[id] ? previous : { ...previous, [id]: true }));
            }
            scheduleListRefresh();
            return;
        }

        if (event.kind === ORG_EVENT_READ_UPDATED) {
            const reader = event.data["actor_id"];
            if (selfId !== null && reader === selfId) {
                setUnread((previous) => {
                    if (previous[id] === undefined) return previous;
                    const next = { ...previous };
                    delete next[id];
                    return next;
                });
                setPending((previous) => {
                    if (previous[id] === undefined) return previous;
                    const next = { ...previous };
                    delete next[id];
                    return next;
                });
            }
            scheduleListRefresh();
            return;
        }

        if (event.kind === ORG_EVENT_MESSAGE_UPDATED) {
            if (selectedIdRef.current === id) {
                void loadMessages(id, "merge");
            }
            scheduleListRefresh();
            return;
        }

        if (event.kind === ORG_EVENT_CONVERSATION_UPDATED) {
            const previous = conversationsRef.current.find((conversation) => conversation.id === id);
            if (previous !== undefined) {
                const change = participantChange(participantIds(previous), event.data);
                if (change !== null) {
                    appendSystemEvents(id, systemEventsFor(change, Date.now(), `event-${event.id}`));
                }
            }
            scheduleListRefresh();
        }
    };
    applyEventRef.current = applyInternalEvent;

    const handleEvent = (event: OrgEvent) => {
        const messageUpdated = parseMessageUpdatedEvent(event);
        if (messageUpdated !== null) {
            const id = messageUpdated.conversationId;
            const internal =
                isInternalEvent(event) ||
                conversationsRef.current.some((conversation) => conversation.id === id);
            if (internal) {
                if (!baselineReadyRef.current) {
                    if (queuedEventsRef.current.length < MAX_QUEUED_EVENTS) {
                        queuedEventsRef.current.push(event);
                    }
                    return;
                }
                applyEventRef.current(event);
                return;
            }
            if (personalIdsRef.current.has(id)) schedulePersonalRefresh();
            return;
        }
        if (isInternalEvent(event)) {
            if (!baselineReadyRef.current) {
                if (queuedEventsRef.current.length < MAX_QUEUED_EVENTS) {
                    queuedEventsRef.current.push(event);
                }
                return;
            }
            applyEventRef.current(event);
            return;
        }
        if (!PERSONAL_EVENT_KINDS.has(event.kind)) return;
        const id = event.conversationId;
        if (id === null) return;
        if (
            event.kind !== ORG_EVENT_MESSAGE_CREATED &&
            !personalIdsRef.current.has(id)
        ) {
            return;
        }
        schedulePersonalRefresh();
    };

    const feed = useOrgEvents(active ? orgId : null, {
        actorId: selfId,
        loadUnread: false,
        onEvent: handleEvent,
    });

    const applyConversation = (updated: InternalConversation) => {
        setConversations((previous) =>
            previous.map((conversation) =>
                conversation.id === updated.id ? { ...conversation, ...updated } : conversation,
            ),
        );
    };

    const send = async (
        text: string,
        replyToMessageId?: string,
    ): Promise<ReplySendOutcome> => {
        if (selected === null || sending || !canWrite) return false;
        const clean = text.trim();
        if (clean === "") return false;
        setSending(true);
        setSendError(null);
        try {
            const message = await sendInternalMessage(
                orgId,
                selected.id,
                clean,
                replyToMessageId,
            );
            commitMessages((previous) => mergeMessages(previous, [message]));
            setMessageNames((previous) => namesFromMessages(previous, [message]));
            setThreadPreviews((previous) => ({
                ...previous,
                [selected.id]: {
                    author: message.author_id,
                    authorName: message.author_name,
                    text: message.text,
                    createdAt: message.created_at,
                },
            }));
            return true;
        } catch (failure) {
            if (isReplyTargetNotFoundError(failure)) return "reply_target_not_found";
            setSendError(t("internal.sendError"));
            return false;
        } finally {
            setSending(false);
        }
    };

    const markRead = () => {
        if (selected === null || messages.length === 0) return;
        setMarkingRead(true);
        setReadError(null);
        void (async () => {
            try {
                const last = messages[messages.length - 1]?.id ?? null;
                await markInternalRead(orgId, selected.id, last);
                setUnread((previous) => {
                    if (previous[selected.id] === undefined) return previous;
                    const next = { ...previous };
                    delete next[selected.id];
                    return next;
                });
                setPending((previous) => {
                    if (previous[selected.id] === undefined) return previous;
                    const next = { ...previous };
                    delete next[selected.id];
                    return next;
                });
            } catch {
                setReadError(t("internal.readError"));
            } finally {
                setMarkingRead(false);
            }
        })();
    };

    const addParticipant = (actorId: string) => {
        if (selected === null) return;
        setParticipantsBusy(true);
        setParticipantsError(null);
        void (async () => {
            try {
                const updated = await addInternalParticipants(orgId, selected.id, [actorId]);
                applyConversation(updated);
                appendSystemEvents(
                    selected.id,
                    systemEventsFor(
                        { actorId: selfId ?? "", added: [actorId], removed: [], left: [] },
                        Date.now(),
                        "local-add",
                    ),
                );
            } catch {
                setParticipantsError(t("internal.participantsError"));
            } finally {
                setParticipantsBusy(false);
            }
        })();
    };

    const removeParticipant = (actorId: string) => {
        if (selected === null) return;
        setParticipantsBusy(true);
        setParticipantsError(null);
        void (async () => {
            try {
                const updated = await removeInternalParticipant(orgId, selected.id, actorId);
                applyConversation(updated);
                appendSystemEvents(
                    selected.id,
                    systemEventsFor(
                        { actorId: selfId ?? "", added: [], removed: [actorId], left: [] },
                        Date.now(),
                        "local-remove",
                    ),
                );
            } catch {
                setParticipantsError(t("internal.participantsError"));
            } finally {
                setParticipantsBusy(false);
            }
        })();
    };

    const leave = () => {
        if (selected === null) return;
        setParticipantsBusy(true);
        setParticipantsError(null);
        void (async () => {
            try {
                await leaveInternalConversation(orgId, selected.id);
                setConversations((previous) =>
                    previous.filter((conversation) => conversation.id !== selected.id),
                );
                setDrawerOpen(false);
                navigate(listPath);
            } catch {
                setParticipantsError(t("internal.leaveError"));
            } finally {
                setParticipantsBusy(false);
            }
        })();
    };

    const startConversation = (input: NewInternalConversationInput) => {
        setCreateError(null);
        if (input.type === "direct" && input.participantIds.length === 1) {
            const other = input.participantIds[0];
            const existing = conversations.find(
                (conversation) =>
                    !isGroup(conversation) &&
                    conversation.participants.length === 2 &&
                    conversation.participants.some(
                        (participant) => participant.actor_id === other,
                    ) &&
                    conversation.participants.some(
                        (participant) => participant.actor_id === selfId,
                    ),
            );
            if (existing !== undefined) {
                setNewOpen(false);
                navigate(`${listPath}/${encodeURIComponent(existing.id)}`);
                return;
            }
        }
        setCreating(true);
        void (async () => {
            try {
                const created = await createInternalConversation(orgId, {
                    title: input.title,
                    participant_ids: input.participantIds,
                });
                setConversations((previous) =>
                    sortConversations([created, ...previous.filter((item) => item.id !== created.id)]),
                );
                setNewOpen(false);
                navigate(`${listPath}/${encodeURIComponent(created.id)}`);
                void loadConversations(true);
            } catch {
                setCreateError(t("internal.createError"));
            } finally {
                setCreating(false);
            }
        })();
    };

    const actors = useMemo(() => flattenActors(memberGroups), [memberGroups]);
    const memberDepartments = useMemo(() => {
        const map: Record<string, string> = {};
        for (const group of memberGroups) {
            for (const actor of group.actor_ids ?? []) map[actor] = group.department_id;
        }
        return map;
    }, [memberGroups]);
    const candidates = useMemo(
        () =>
            selected === null
                ? []
                : actors.filter(
                      (actorId) =>
                          actorId !== selfId &&
                          !selected.participants.some(
                              (participant) => participant.actor_id === actorId,
                          ),
                  ),
        [actors, selected, selfId],
    );
    const newCandidates = useMemo(
        () => actors.filter((actorId) => actorId !== selfId),
        [actors, selfId],
    );

    const conversationTitleOf = useCallback(
        (conversation: InternalConversation) =>
            conversationTitle(conversation, names, selfId, t("internal.groupFallback")),
        [names, selfId, t],
    );

    useEffect(() => {
        if (!newOpen) setCreateError(null);
    }, [newOpen]);

    useEffect(() => {
        if (!drawerOpen) setParticipantsError(null);
    }, [drawerOpen]);

    const value = useMemo<InternalInboxContextValue>(
        () => ({
            active,
            orgId,
            listPath,
            selfId,
            selfName,
            canWrite,
            manager,
            conversations,
            conversationsCount: conversations.length,
            personalConversations,
            listLoading: listLoading || personalLoading,
            listError,
            reloadList: () => setListToken((value) => value + 1),
            names,
            previews,
            pending,
            unread,
            systemEvents,
            memberDepartments,
            departmentNames,
            selectedId,
            selected,
            messages,
            messagesLoading,
            messagesFailed,
            reloadMessages: () => setMessagesToken((value) => value + 1),
            sending,
            sendError,
            send,
            markingRead,
            readError,
            markRead,
            drawerOpen,
            setDrawerOpen,
            participantsBusy,
            participantsError,
            candidates,
            addParticipant,
            removeParticipant,
            leave,
            newOpen,
            setNewOpen,
            creating,
            createError,
            newCandidates,
            startConversation,
            feedStatus: feed.status,
            reconnectFeed: feed.reconnect,
            conversationTitleOf,
        }),
        [
            active,
            orgId,
            listPath,
            selfId,
            selfName,
            canWrite,
            manager,
            conversations,
            personalConversations,
            listLoading,
            personalLoading,
            listError,
            names,
            previews,
            pending,
            unread,
            systemEvents,
            memberDepartments,
            departmentNames,
            selectedId,
            selected,
            messages,
            messagesLoading,
            messagesFailed,
            sending,
            sendError,
            markingRead,
            readError,
            drawerOpen,
            participantsBusy,
            participantsError,
            candidates,
            newOpen,
            creating,
            createError,
            newCandidates,
            feed.status,
            feed.reconnect,
            conversationTitleOf,
        ],
    );

    return <InternalInboxContext.Provider value={value}>{children}</InternalInboxContext.Provider>;
}

export function internalActorLabel(actorId: string, names: InternalNames): string {
    return actorLabel(actorId, names);
}
