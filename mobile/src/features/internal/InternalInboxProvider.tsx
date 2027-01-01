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
import { useRouter } from "expo-router";
import {
    ORG_EVENT_CONVERSATION_UPDATED,
    ORG_EVENT_MESSAGE_CREATED,
    ORG_EVENT_MESSAGE_UPDATED,
    ORG_EVENT_READ_UPDATED,
    type OrgEvent,
} from "@console/api/events";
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
} from "@console/api/internalChat";
import { listStructure } from "@console/api/structure";
import type { InboxLastMessageMedia } from "@console/api/inbox";
import { messagePreviewText } from "@console/media/mediaText";
import { useInternalReadMarker } from "@console/components/inbox/useReadMarker";
import type { ReplyTarget } from "@console/replies/types";
import {
    actorIdForUserId,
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
} from "@console/components/internal/internalData";
import { useI18n } from "../../i18n";
import { useSession } from "../../session";
import { useOrgEventsContext, type OrgEventsContextValue } from "../../shell";

const MANAGER_ROLES = new Set(["manager", "admin", "owner"]);

export const INTERNAL_MESSAGE_LIMIT = 2000;

type LoadMode = "replace" | "merge" | "after";

function internalMessageMedia(
    message: InternalMessage,
): InboxLastMessageMedia | null {
    const attachment = message.attachments?.[0];
    if (attachment === undefined) return null;
    const kind = attachment.kind ?? null;
    if (kind === null) return null;
    return {
        kind,
        duration_ms: attachment.duration_ms ?? null,
        name: attachment.name ?? null,
        transcription: attachment.transcription_text ?? null,
    };
}

function isInternalMessageUpdated(
    event: OrgEvent,
    selectedId: string | null,
    conversations: readonly InternalConversation[],
): boolean {
    if (event.kind !== ORG_EVENT_MESSAGE_UPDATED) return false;
    const id = event.conversationId;
    if (id === null) return false;
    return id === selectedId || conversations.some((conversation) => conversation.id === id);
}

export const INTERNAL_LIST_REFRESH_MS = 500;

export type NewInternalConversationInput = {
    title?: string | null;
    type: "direct" | "group";
    participantIds: string[];
};

export type InternalOutgoingMessage = {
    key: string;
    conversationId: string;
    text: string;
    createdAt: number;
    authorId: string | null;
    authorName: string;
    status: "sending" | "failed";
    reply: ReplyTarget | null;
};

export type InternalInboxContextValue = {
    orgId: string;
    listPath: string;
    selfId: string | null;
    selfName: string;
    canWrite: boolean;
    manager: boolean;
    conversations: InternalConversation[];
    conversationsCount: number;
    listLoading: boolean;
    listError: unknown;
    reloadList: () => void;
    names: InternalNames;
    previews: Record<string, InternalPreview>;
    pending: Record<string, boolean>;
    unread: Record<string, number>;
    unreadOnOpen: Record<string, number>;
    systemEvents: Record<string, InternalSystemEvent[]>;
    memberDepartments: Record<string, string>;
    departmentNames: Record<string, string>;
    selectedId: string | null;
    selected: InternalConversation | null;
    messages: InternalMessage[];
    outgoing: InternalOutgoingMessage[];
    messagesLoading: boolean;
    messagesFailed: boolean;
    reloadMessages: () => void;
    sending: boolean;
    sendError: string | null;
    send: (text: string, reply?: ReplyTarget | null) => Promise<boolean>;
    retryOutgoing: (key: string) => void;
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
    feedStatus: OrgEventsContextValue["status"];
    reconnectFeed: () => void;
    conversationTitleOf: (conversation: InternalConversation) => string;
    openConversation: (conversationId: string) => void;
    backToList: () => void;
    openInbox: () => void;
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

function sortConversations(items: InternalConversation[]): InternalConversation[] {
    return [...items].sort((left, right) => lastActivityAt(right) - lastActivityAt(left));
}

function withoutKey<T>(source: Record<string, T>, key: string): Record<string, T> {
    if (source[key] === undefined) return source;
    const next = { ...source };
    delete next[key];
    return next;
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

export type InternalInboxProviderProps = {
    orgId: string;
    conversationId?: string | null;
    children?: ReactNode;
};

export function InternalInboxProvider({
    orgId,
    conversationId = null,
    children,
}: InternalInboxProviderProps) {
    const router = useRouter();
    const { translate: t, locale } = useI18n();
    const { session, canWrite } = useSession();
    const orgEvents = useOrgEventsContext();
    const selectedId = conversationId === null || conversationId === "" ? null : conversationId;

    const sessionUserId = session?.user?.id ?? null;
    const normalizedSelfId = sessionUserId === null ? "" : actorIdForUserId(sessionUserId);
    const selfId = normalizedSelfId === "" ? null : normalizedSelfId;
    const selfName =
        session?.user?.display_name?.trim() || session?.user?.email?.trim() || "";
    const manager = MANAGER_ROLES.has(session?.role ?? "");
    const listPath = `/orgs/${encodeURIComponent(orgId)}/internal`;

    const [conversations, setConversations] = useState<InternalConversation[]>([]);
    const [listLoading, setListLoading] = useState(true);
    const [listError, setListError] = useState<unknown>(null);
    const [listToken, setListToken] = useState(0);
    const [memberGroups, setMemberGroups] = useState<InternalMemberGroup[]>([]);
    const [departmentNames, setDepartmentNames] = useState<Record<string, string>>({});
    const [messageNames, setMessageNames] = useState<InternalNames>({});
    const [threadPreviews, setThreadPreviews] = useState<Record<string, InternalPreview>>({});
    const [pending, setPending] = useState<Record<string, boolean>>({});
    const [unread, setUnread] = useState<Record<string, number>>({});
    const [unreadOnOpen, setUnreadOnOpen] = useState<Record<string, number>>({});
    const [systemEvents, setSystemEvents] = useState<Record<string, InternalSystemEvent[]>>({});
    const [baselineReady, setBaselineReady] = useState(false);

    const [messages, setMessages] = useState<InternalMessage[]>([]);
    const [outgoing, setOutgoing] = useState<InternalOutgoingMessage[]>([]);
    const [messagesLoading, setMessagesLoading] = useState(false);
    const [messagesFailed, setMessagesFailed] = useState(false);
    const [messagesLoaded, setMessagesLoaded] = useState(false);
    const [messagesToken, setMessagesToken] = useState(0);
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
    const orgIdRef = useRef(orgId);
    orgIdRef.current = orgId;
    const outgoingRef = useRef(outgoing);
    outgoingRef.current = outgoing;
    const outgoingSeqRef = useRef(0);
    const sendingRef = useRef(false);
    const messagesRef = useRef<InternalMessage[]>([]);
    const messagesScopeRef = useRef("");
    const messagesSeqRef = useRef(0);
    const messagesInitialLoadingRef = useRef(false);
    const queuedMessagesRefreshRef = useRef<{ id: string; mode: "merge" | "after" } | null>(
        null,
    );
    const loadMessagesRef = useRef<(id: string, mode: LoadMode) => Promise<void>>(
        async () => undefined,
    );
    const commitMessages = useCallback(
        (next: InternalMessage[] | ((previous: InternalMessage[]) => InternalMessage[])) => {
            const value =
                typeof next === "function" ? next(messagesRef.current) : next;
            messagesRef.current = value;
            setMessages(value);
        },
        [],
    );

    const newestMessageId =
        messages.length === 0 ? null : (messages[messages.length - 1]?.id ?? null);

    const resetInternalUnread = orgEvents.resetInternalUnread;

    useInternalReadMarker({
        orgId,
        conversationId: selectedId,
        targetId: newestMessageId,
        ready: messagesLoaded && !messagesLoading && !messagesFailed,
        enabled: selectedId !== null && selected !== null,
        onMarked: () => {
            if (selectedId === null) return;
            setUnread((previous) => withoutKey(previous, selectedId));
            setPending((previous) => withoutKey(previous, selectedId));
            resetInternalUnread(selectedId);
        },
    });

    const baselineReadyRef = useRef(false);
    const baselineSeqRef = useRef(0);
    const conversationSeqRef = useRef<Record<string, number>>({});
    const processedEventRef = useRef(0);
    const applyEventRef = useRef<(event: OrgEvent) => void>(() => undefined);
    const refreshTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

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

    const listPreviews = useMemo(() => {
        const base = previewsFromConversations(conversations);
        const next: Record<string, InternalPreview> = {};
        for (const conversation of conversations) {
            const entry = base[conversation.id];
            if (entry === undefined) continue;
            const last = conversation.last_message;
            next[conversation.id] = {
                ...entry,
                text:
                    last === null || last === undefined
                        ? entry.text
                        : messagePreviewText(
                              { text: last.text, media: last.media ?? null },
                              locale,
                          ),
            };
        }
        return next;
    }, [conversations, locale]);
    const previews = useMemo(
        () => mergePreviews(listPreviews, threadPreviews),
        [listPreviews, threadPreviews],
    );

    const activeOutgoing = useMemo(
        () =>
            selectedId === null
                ? []
                : outgoing.filter((item) => item.conversationId === selectedId),
        [outgoing, selectedId],
    );
    const sending = activeOutgoing.some((item) => item.status === "sending");

    const clearRefreshTimer = useCallback(() => {
        if (refreshTimerRef.current === null) return;
        clearTimeout(refreshTimerRef.current);
        refreshTimerRef.current = null;
    }, []);

    useEffect(() => clearRefreshTimer, [clearRefreshTimer]);

    const loadConversations = useCallback(
        async (silent: boolean) => {
            const requestedOrg = orgId;
            if (!silent) {
                setListLoading(true);
                setListError(null);
            }
            try {
                const page = await listInternalConversations(requestedOrg);
                if (orgIdRef.current !== requestedOrg) return;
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
                if (!silent) {
                    const openId = selectedIdRef.current;
                    if (openId !== null) {
                        const counts = unreadFromList(page.items, null);
                        const openCount = counts[openId];
                        if (openCount !== undefined) {
                            setUnreadOnOpen((previous) =>
                                previous[openId] === undefined
                                    ? { ...previous, [openId]: openCount }
                                    : previous,
                            );
                        }
                    }
                    setUnread(unreadFromList(page.items, openId));
                    setBaselineReady(true);
                }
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

    const scheduleListRefresh = useCallback(() => {
        clearRefreshTimer();
        refreshTimerRef.current = setTimeout(() => {
            refreshTimerRef.current = null;
            void loadConversations(true);
        }, INTERNAL_LIST_REFRESH_MS);
    }, [clearRefreshTimer, loadConversations]);

    useEffect(() => {
        baselineReadyRef.current = false;
        baselineSeqRef.current = 0;
        conversationSeqRef.current = {};
        processedEventRef.current = 0;
        setBaselineReady(false);
        setMessageNames({});
        setThreadPreviews({});
        setPending({});
        setUnread({});
        setUnreadOnOpen({});
        setSystemEvents({});
        setOutgoing([]);
    }, [orgId]);

    useEffect(() => {
        void loadConversations(false);
    }, [loadConversations, listToken]);

    useEffect(() => {
        let current = true;
        listOrganizationMembers(orgId)
            .then((groups) => {
                if (current) setMemberGroups(Array.isArray(groups) ? groups : []);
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
    }, [orgId]);

    const applyPreview = useCallback(
        (id: string, messagesNow: readonly InternalMessage[]) => {
            const preview = previewFromMessages(messagesNow);
            const last = messagesNow[messagesNow.length - 1];
            if (preview === null || last === undefined) return;
            setThreadPreviews((previous) => ({
                ...previous,
                [id]: {
                    ...preview,
                    text: messagePreviewText(
                        {
                            text: last.text,
                            media: internalMessageMedia(last),
                        },
                        locale,
                    ),
                },
            }));
        },
        [locale],
    );

    const loadMessages = useCallback(
        async (id: string, mode: LoadMode) => {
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
                            const page = await listInternalMessages(orgId, id, cursor);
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
                        if (
                            selectedIdRef.current !== id ||
                            messagesSeqRef.current !== seq
                        ) {
                            return;
                        }
                        if (collected.length > 0) {
                            commitMessages((previous) => mergeMessages(previous, collected));
                            setMessageNames((previous) =>
                                namesFromMessages(previous, collected),
                            );
                            applyPreview(id, messagesRef.current);
                        }
                        setMessagesLoaded(true);
                        setMessagesFailed(false);
                        setPending((previous) => withoutKey(previous, id));
                        return;
                    }
                }
                let collected: InternalMessage[] = [];
                let cursor: string | null = null;
                let page = await listInternalMessages(orgId, id, cursor);
                if (selectedIdRef.current !== id || messagesSeqRef.current !== seq) return;
                collected = mergeMessages(collected, page.items);
                cursor = page.next_cursor;
                while (cursor !== null && collected.length < INTERNAL_MESSAGE_LIMIT) {
                    page = await listInternalMessages(orgId, id, cursor);
                    if (
                        selectedIdRef.current !== id ||
                        messagesSeqRef.current !== seq
                    ) {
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
                applyPreview(id, messagesRef.current);
                setPending((previous) => withoutKey(previous, id));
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
        [applyPreview, commitMessages, orgId],
    );
    loadMessagesRef.current = loadMessages;

    useEffect(() => {
        if (selectedId === null) {
            messagesScopeRef.current = "";
            messagesInitialLoadingRef.current = false;
            queuedMessagesRefreshRef.current = null;
            messagesSeqRef.current += 1;
            commitMessages([]);
            setMessagesFailed(false);
            setMessagesLoaded(false);
            setMessagesLoading(false);
            setSendError(null);
            setReadError(null);
            return;
        }
        setMessagesLoaded(false);
        setUnread((previous) => withoutKey(previous, selectedId));
        setSendError(null);
        setReadError(null);
        void loadMessages(selectedId, "replace");
    }, [selectedId, loadMessages, messagesToken, commitMessages]);

    useEffect(() => {
        setOutgoing([]);
    }, [selectedId]);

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

        if (event.kind === ORG_EVENT_MESSAGE_UPDATED) {
            if (selectedIdRef.current === id) {
                void loadMessages(id, "merge");
            } else {
                scheduleListRefresh();
            }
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
                setUnread((previous) => withoutKey(previous, id));
                setPending((previous) => withoutKey(previous, id));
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

    useEffect(() => {
        if (!baselineReady) return;
        const fresh = orgEvents.events.filter((event) => event.id > processedEventRef.current);
        if (fresh.length === 0) return;
        let maxId = processedEventRef.current;
        for (const event of fresh) {
            if (event.id > maxId) maxId = event.id;
            if (
                isInternalEvent(event) ||
                isInternalMessageUpdated(
                    event,
                    selectedIdRef.current,
                    conversationsRef.current,
                )
            ) {
                applyEventRef.current(event);
            }
        }
        processedEventRef.current = maxId;
    }, [orgEvents.events, baselineReady]);

    const generationRef = useRef(orgEvents.openGeneration);
    useEffect(() => {
        if (orgEvents.openGeneration <= generationRef.current) {
            generationRef.current = orgEvents.openGeneration;
            return;
        }
        generationRef.current = orgEvents.openGeneration;
        if (!baselineReadyRef.current) return;
        void loadConversations(true);
        if (selectedIdRef.current !== null) {
            void loadMessages(selectedIdRef.current, "merge");
        }
    }, [orgEvents.openGeneration, loadConversations, loadMessages]);

    const applyConversation = (updated: InternalConversation) => {
        setConversations((previous) =>
            previous.map((conversation) =>
                conversation.id === updated.id ? { ...conversation, ...updated } : conversation,
            ),
        );
    };

    const deliver = useCallback(
        async (
            key: string,
            conversationId: string,
            text: string,
            reply: ReplyTarget | null,
        ): Promise<boolean> => {
            try {
                const message =
                    reply === null
                        ? await sendInternalMessage(orgId, conversationId, text)
                        : await sendInternalMessage(
                              orgId,
                              conversationId,
                              text,
                              reply.message_id,
                          );
                setOutgoing((previous) => previous.filter((item) => item.key !== key));
                setMessageNames((previous) => namesFromMessages(previous, [message]));
                setThreadPreviews((previous) => ({
                    ...previous,
                    [conversationId]: {
                        author: message.author_id,
                        authorName: message.author_name,
                        text: message.text,
                        createdAt: message.created_at,
                    },
                }));
                setConversations((previous) =>
                    previous.map((conversation) =>
                        conversation.id === conversationId
                            ? {
                                  ...conversation,
                                  last_message: {
                                      id: message.id,
                                      author_id: message.author_id ?? "",
                                      author_name: message.author_name,
                                      text: message.text,
                                      created_at: message.created_at,
                                  },
                                  last_message_at: message.created_at,
                                  updated_at: Math.max(
                                      conversation.updated_at,
                                      message.created_at,
                                  ),
                              }
                            : conversation,
                    ),
                );
                if (selectedIdRef.current === conversationId) {
                    commitMessages((previous) => mergeMessages(previous, [message]));
                }
                setSendError(null);
                return true;
            } catch {
                setOutgoing((previous) =>
                    previous.map((item) =>
                        item.key === key ? { ...item, status: "failed" } : item,
                    ),
                );
                setSendError(t("internal.sendError"));
                return false;
            }
        },
        [commitMessages, orgId, t],
    );

    const send = async (
        text: string,
        reply: ReplyTarget | null = null,
    ): Promise<boolean> => {
        if (selectedId === null || !canWrite || sendingRef.current) return false;
        const clean = text.trim();
        if (clean === "") return false;
        sendingRef.current = true;
        const key = `out:${outgoingSeqRef.current}`;
        outgoingSeqRef.current += 1;
        const item: InternalOutgoingMessage = {
            key,
            conversationId: selectedId,
            text: clean,
            createdAt: Date.now(),
            authorId: selfId,
            authorName: selfName,
            status: "sending",
            reply,
        };
        setOutgoing((previous) => [...previous, item]);
        setSendError(null);
        try {
            return await deliver(key, selectedId, clean, reply);
        } finally {
            sendingRef.current = false;
        }
    };

    const retryOutgoing = (key: string) => {
        const item = outgoingRef.current.find((entry) => entry.key === key);
        if (item === undefined || item.status !== "failed" || !canWrite || sendingRef.current) {
            return;
        }
        sendingRef.current = true;
        setOutgoing((previous) =>
            previous.map((entry) =>
                entry.key === key ? { ...entry, status: "sending" } : entry,
            ),
        );
        setSendError(null);
        void deliver(key, item.conversationId, item.text, item.reply).finally(() => {
            sendingRef.current = false;
        });
    };

    const markRead = () => {
        if (selected === null || messages.length === 0 || markingRead) return;
        setMarkingRead(true);
        setReadError(null);
        void (async () => {
            try {
                const last = messages[messages.length - 1]?.id ?? null;
                await markInternalRead(orgId, selected.id, last);
                setUnread((previous) => withoutKey(previous, selected.id));
                setPending((previous) => withoutKey(previous, selected.id));
                resetInternalUnread(selected.id);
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
                router.replace(listPath);
            } catch {
                setParticipantsError(t("internal.leaveError"));
            } finally {
                setParticipantsBusy(false);
            }
        })();
    };

    const openConversation = useCallback(
        (conversationId: string) => {
            router.push(`${listPath}/${encodeURIComponent(conversationId)}`);
        },
        [listPath, router],
    );

    const backToList = useCallback(() => {
        const historyRouter = router as typeof router & { canGoBack?: () => boolean };
        if (
            typeof historyRouter.canGoBack === "function" &&
            historyRouter.canGoBack()
        ) {
            router.back();
            return;
        }
        router.replace(listPath);
    }, [listPath, router]);

    const openInbox = useCallback(() => {
        router.replace(`/orgs/${encodeURIComponent(orgId)}/inbox`);
    }, [orgId, router]);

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
                router.replace(`${listPath}/${encodeURIComponent(existing.id)}`);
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
                    sortConversations([
                        created,
                        ...previous.filter((item) => item.id !== created.id),
                    ]),
                );
                setNewOpen(false);
                router.replace(`${listPath}/${encodeURIComponent(created.id)}`);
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
            orgId,
            listPath,
            selfId,
            selfName,
            canWrite,
            manager,
            conversations,
            conversationsCount: conversations.length,
            listLoading,
            listError,
            reloadList: () => setListToken((current) => current + 1),
            names,
            previews,
            pending,
            unread,
            unreadOnOpen,
            systemEvents,
            memberDepartments,
            departmentNames,
            selectedId,
            selected,
            messages,
            outgoing: activeOutgoing,
            messagesLoading,
            messagesFailed,
            reloadMessages: () => setMessagesToken((current) => current + 1),
            sending,
            sendError,
            send,
            retryOutgoing,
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
            feedStatus: orgEvents.status,
            reconnectFeed: orgEvents.reconnect,
            conversationTitleOf,
            openConversation,
            backToList,
            openInbox,
        }),
        [
            orgId,
            listPath,
            selfId,
            selfName,
            canWrite,
            manager,
            conversations,
            listLoading,
            listError,
            names,
            previews,
            pending,
            unread,
            unreadOnOpen,
            systemEvents,
            memberDepartments,
            departmentNames,
            selectedId,
            selected,
            messages,
            activeOutgoing,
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
            orgEvents.status,
            orgEvents.reconnect,
            conversationTitleOf,
            openConversation,
            backToList,
            openInbox,
        ],
    );

    return <InternalInboxContext.Provider value={value}>{children}</InternalInboxContext.Provider>;
}
