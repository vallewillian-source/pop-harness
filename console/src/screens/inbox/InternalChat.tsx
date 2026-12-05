import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useNavigate, useParams } from "react-router-dom";
import {
    IconPlus,
    SofaBanner,
    SofaButton,
    SofaCountChip,
    SofaFilterToggle,
    SofaSearchField,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import { ORG_EVENT_CONVERSATION_UPDATED, ORG_EVENT_MESSAGE_CREATED, type OrgEvent } from "../../api/events";
import {
    addInternalParticipants,
    createInternalConversation,
    leaveInternalConversation,
    listInternalConversations,
    listInternalMessages,
    listOrganizationActors,
    markInternalRead,
    removeInternalParticipant,
    sendInternalMessage,
    type InternalConversation,
    type InternalMessage,
} from "../../api/internalChat";
import { useOrgEvents } from "../../hooks/useOrgEvents";
import { useI18n } from "../../i18n";
import { useSession } from "../../session/Session";
import {
    InternalDenied,
    InternalEmpty,
    InternalError,
    InternalListSkeleton,
    InternalUnavailable,
} from "../../components/internal/InternalChatStates";
import { InternalConversationRow } from "../../components/internal/InternalConversationRow";
import { InternalParticipantsDrawer } from "../../components/internal/InternalParticipantsDrawer";
import { InternalThread } from "../../components/internal/InternalThread";
import {
    NewInternalConversationModal,
    type NewInternalConversationInput,
} from "../../components/internal/NewInternalConversationModal";
import {
    actorLabel,
    conversationTitle,
    isGroup,
    isInternalEvent,
    lastActivityAt,
    mergeMessages,
    namesFromMessages,
    participantChange,
    participantIds,
    previewFromMessages,
    systemEventsFor,
    unreadAfterInternalMessage,
    type InternalNames,
    type InternalPreview,
    type InternalSystemEvent,
} from "../../components/internal/internalData";
import "../../styles/internal.css";

const MANAGER_ROLES = new Set(["manager", "admin", "owner"]);

function sortConversations(items: InternalConversation[]): InternalConversation[] {
    return [...items].sort((left, right) => lastActivityAt(right) - lastActivityAt(left));
}

export function InternalChat() {
    const { orgId = "", conversationId } = useParams();
    const navigate = useNavigate();
    const { translate: t } = useI18n();
    const { session, canWrite } = useSession();
    const selfId = session?.user?.id ?? null;
    const orgName = session?.orgs.find((org) => org.id === orgId)?.name ?? "";
    const manager =
        session?.kind === "token" || MANAGER_ROLES.has(session?.role ?? "");
    const listPath = `/orgs/${encodeURIComponent(orgId)}/inbox/internal`;
    const selectedId = conversationId ?? null;

    const [conversations, setConversations] = useState<InternalConversation[]>([]);
    const [listLoading, setListLoading] = useState(true);
    const [listError, setListError] = useState<unknown>(null);
    const [listToken, setListToken] = useState(0);
    const [actors, setActors] = useState<string[]>([]);
    const [names, setNames] = useState<InternalNames>({});
    const [previews, setPreviews] = useState<Record<string, InternalPreview>>({});
    const [pending, setPending] = useState<Record<string, boolean>>({});
    const [unread, setUnread] = useState<Record<string, number>>({});
    const [search, setSearch] = useState("");
    const [unreadOnly, setUnreadOnly] = useState(false);

    const [messages, setMessages] = useState<InternalMessage[]>([]);
    const [messagesLoading, setMessagesLoading] = useState(false);
    const [messagesFailed, setMessagesFailed] = useState(false);
    const [messagesToken, setMessagesToken] = useState(0);
    const [draft, setDraft] = useState("");
    const [sending, setSending] = useState(false);
    const [sendError, setSendError] = useState<string | null>(null);
    const [markingRead, setMarkingRead] = useState(false);
    const [readError, setReadError] = useState<string | null>(null);
    const [systemEvents, setSystemEvents] = useState<Record<string, InternalSystemEvent[]>>({});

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

    useEffect(() => {
        const user = session?.user;
        if (user === null || user === undefined) return;
        const name = user.display_name.trim() || user.email.trim();
        if (name === "") return;
        setNames((previous) =>
            previous[user.id] === name ? previous : { ...previous, [user.id]: name },
        );
    }, [session]);

    const loadConversations = useCallback(
        async (silent: boolean) => {
            if (!silent) {
                setListLoading(true);
                setListError(null);
            }
            try {
                const page = await listInternalConversations(orgId);
                setConversations(sortConversations(page.items));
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

    useEffect(() => {
        void loadConversations(false);
    }, [loadConversations, listToken]);

    useEffect(() => {
        let active = true;
        listOrganizationActors(orgId)
            .then((list) => {
                if (active) setActors(list);
            })
            .catch(() => undefined);
        return () => {
            active = false;
        };
    }, [orgId]);

    const loadMessages = useCallback(
        async (id: string, silent: boolean) => {
            if (!silent) {
                setMessages([]);
                setMessagesLoading(true);
                setMessagesFailed(false);
            }
            try {
                const page = await listInternalMessages(orgId, id);
                if (selectedIdRef.current !== id) return;
                setMessages(page.items);
                setNames((previous) => namesFromMessages(previous, page.items));
                const preview = previewFromMessages(page.items);
                if (preview !== null) {
                    setPreviews((previous) => ({ ...previous, [id]: preview }));
                }
                setPending((previous) => {
                    if (previous[id] === undefined) return previous;
                    const next = { ...previous };
                    delete next[id];
                    return next;
                });
                setMessagesFailed(false);
            } catch {
                if (selectedIdRef.current !== id) return;
                if (!silent) {
                    setMessages([]);
                    setMessagesFailed(true);
                }
            } finally {
                if (!silent && selectedIdRef.current === id) setMessagesLoading(false);
            }
        },
        [orgId],
    );

    useEffect(() => {
        if (selectedId === null) {
            setMessages([]);
            setMessagesFailed(false);
            setMessagesLoading(false);
            setDraft("");
            setSendError(null);
            setReadError(null);
            return;
        }
        setDraft("");
        setSendError(null);
        setReadError(null);
        void loadMessages(selectedId, false);
    }, [selectedId, loadMessages, messagesToken]);

    const handleEvent = (event: OrgEvent) => {
        if (!isInternalEvent(event)) return;
        const id = event.conversationId;
        if (id === null) return;

        if (event.kind === ORG_EVENT_MESSAGE_CREATED) {
            const author = typeof event.data["author_id"] === "string" ? event.data["author_id"] : null;
            const authorName =
                typeof event.data["author_name"] === "string" ? event.data["author_name"] : null;
            if (author !== null && authorName !== null) {
                setNames((previous) =>
                    previous[author] === authorName ? previous : { ...previous, [author]: authorName },
                );
            }
            setUnread((previous) =>
                unreadAfterInternalMessage(previous, event, selectedIdRef.current, selfId),
            );
            if (selectedIdRef.current === id) {
                void loadMessages(id, true);
            } else {
                setPending((previous) => (previous[id] ? previous : { ...previous, [id]: true }));
            }
            void loadConversations(true);
            return;
        }

        if (event.kind === ORG_EVENT_CONVERSATION_UPDATED) {
            const previous = conversationsRef.current.find((conversation) => conversation.id === id);
            if (previous !== undefined) {
                const change = participantChange(participantIds(previous), event.data);
                if (change !== null) {
                    appendSystemEvents(
                        id,
                        systemEventsFor(change, Date.now(), `event-${event.id}`),
                    );
                }
            }
            void loadConversations(true);
        }
    };

    const feed = useOrgEvents(orgId, {
        actorId: selfId,
        loadUnread: false,
        onEvent: handleEvent,
    });

    const visible = useMemo(() => {
        const query = search.trim().toLowerCase();
        return conversations.filter((conversation) => {
            if (unreadOnly && (unread[conversation.id] ?? 0) === 0) return false;
            if (query === "") return true;
            const title = conversationTitle(
                conversation,
                names,
                selfId,
                t("internal.groupFallback"),
            ).toLowerCase();
            if (title.includes(query)) return true;
            return conversation.participants.some((participant) =>
                actorLabel(participant.actor_id, names).toLowerCase().includes(query),
            );
        });
    }, [conversations, names, search, selfId, t, unread, unreadOnly]);

    const filtered = search.trim() !== "" || unreadOnly;
    const forbidden = listError instanceof ApiError && listError.status === 403;
    const summary =
        visible.length === 1
            ? t("internal.conversationsCountOne", { count: visible.length })
            : t("internal.conversationsCountMany", { count: visible.length });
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

    const appendSystemEvents = (id: string, events: InternalSystemEvent[]) => {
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
    };

    const applyConversation = (updated: InternalConversation) => {
        setConversations((previous) =>
            previous.map((conversation) =>
                conversation.id === updated.id ? { ...conversation, ...updated } : conversation,
            ),
        );
    };

    const startConversation = async (input: NewInternalConversationInput) => {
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
    };

    const send = async () => {
        if (selected === null || sending || !canWrite) return;
        const text = draft.trim();
        if (text === "") return;
        setSending(true);
        setSendError(null);
        try {
            const message = await sendInternalMessage(orgId, selected.id, text);
            setMessages((previous) => mergeMessages(previous, [message]));
            setPreviews((previous) => ({
                ...previous,
                [selected.id]: { author: message.author_id, text: message.text },
            }));
            setDraft("");
        } catch {
            setSendError(t("internal.sendError"));
        } finally {
            setSending(false);
        }
    };

    const markRead = async () => {
        if (selected === null || messages.length === 0) return;
        setMarkingRead(true);
        setReadError(null);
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
    };

    const addParticipant = async (actorId: string) => {
        if (selected === null) return;
        setParticipantsBusy(true);
        setParticipantsError(null);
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
    };

    const removeParticipant = async (actorId: string) => {
        if (selected === null) return;
        setParticipantsBusy(true);
        setParticipantsError(null);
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
    };

    const leave = async () => {
        if (selected === null) return;
        setParticipantsBusy(true);
        setParticipantsError(null);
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
    };

    const clearFilters = () => {
        setSearch("");
        setUnreadOnly(false);
    };

    const rows = visible.map((conversation) => (
        <li className="poph-internal-list__item" key={conversation.id}>
            <InternalConversationRow
                conversation={conversation}
                selfId={selfId}
                names={names}
                preview={previews[conversation.id] ?? null}
                pending={pending[conversation.id] === true}
                unread={unread[conversation.id] ?? 0}
                active={conversation.id === selectedId}
                now={Date.now()}
            />
        </li>
    ));

    const listBody =
        listLoading && conversations.length === 0 ? (
            <InternalListSkeleton />
        ) : forbidden ? (
            <InternalDenied onBack={() => navigate(`/orgs/${encodeURIComponent(orgId)}/inbox`)} />
        ) : listError !== null && conversations.length === 0 ? (
            <InternalError onRetry={() => setListToken((value) => value + 1)} />
        ) : visible.length === 0 ? (
            <InternalEmpty
                canWrite={canWrite}
                filtered={filtered}
                onCreate={() => setNewOpen(true)}
                onClear={clearFilters}
            />
        ) : (
            <ul className="poph-internal-list">{rows}</ul>
        );

    return (
        <section className="poph-internal">
            <header className="poph-internal-head">
                <div className="poph-internal-head__texts">
                    {orgName !== "" && (
                        <p className="poph-internal-head__eyebrow">
                            {t("internal.eyebrow", { org: orgName })}
                        </p>
                    )}
                    <div className="poph-internal-head__titleline">
                        <h1 className="poph-internal-head__title">{t("internal.pageTitle")}</h1>
                        {!listLoading && listError === null && conversations.length > 0 && (
                            <SofaCountChip className="poph-internal-head__count">
                                {conversations.length}
                            </SofaCountChip>
                        )}
                    </div>
                    <p className="poph-internal-head__description">{t("internal.pageDescription")}</p>
                </div>
                {canWrite && (
                    <SofaButton
                        variant="primary"
                        size="sm"
                        icon={<IconPlus size={14} aria-hidden="true" />}
                        onClick={() => setNewOpen(true)}
                    >
                        {t("internal.newConversation")}
                    </SofaButton>
                )}
            </header>

            {(feed.status === "retrying" || feed.status === "failed") && (
                <SofaBanner className="poph-internal-feed" tone="warn">
                    {t("inbox.feedReconnecting")}
                </SofaBanner>
            )}

            <div className="poph-internal-toolbar">
                <div className="poph-internal-toolbar__left">
                    <SofaSearchField
                        className="poph-internal-toolbar__search"
                        label={t("internal.searchLabel")}
                        value={search}
                        onValueChange={setSearch}
                        placeholder={t("internal.searchPlaceholder")}
                        clearLabel={t("inbox.clearFilters")}
                        size="md"
                    />
                    <SofaFilterToggle
                        label={t("internal.filterUnread")}
                        pressed={unreadOnly}
                        onChange={setUnreadOnly}
                    />
                </div>
                <span className="poph-internal-toolbar__summary">{summary}</span>
            </div>

            <div className={`poph-internal-body${selected !== null ? " poph-internal-body--split" : ""}`}>
                <aside className="poph-internal-listpane" aria-label={t("internal.pageTitle")}>
                    {listBody}
                </aside>
                {selected !== null ? (
                    <InternalThread
                        conversation={selected}
                        messages={messages}
                        systemEvents={systemEvents[selected.id] ?? []}
                        names={names}
                        selfId={selfId}
                        loading={messagesLoading}
                        failed={messagesFailed}
                        unread={unread[selected.id] ?? 0}
                        sending={sending}
                        draft={draft}
                        sendError={sendError}
                        readError={readError}
                        markingRead={markingRead}
                        canWrite={canWrite}
                        onDraftChange={setDraft}
                        onSend={send}
                        onMarkRead={markRead}
                        onOpenParticipants={() => {
                            setParticipantsError(null);
                            setDrawerOpen(true);
                        }}
                        onBack={() => navigate(listPath)}
                        onRetry={() => setMessagesToken((value) => value + 1)}
                    />
                ) : selectedId !== null && !listLoading && listError === null ? (
                    <section className="poph-internal-thread poph-internal-thread--unavailable">
                        <InternalUnavailable onBack={() => navigate(listPath)} />
                    </section>
                ) : null}
            </div>

            {selected !== null && (
                <InternalParticipantsDrawer
                    open={drawerOpen}
                    onOpenChange={setDrawerOpen}
                    conversation={selected}
                    names={names}
                    selfId={selfId}
                    canWrite={canWrite}
                    canRemove={manager || selected.created_by === selfId}
                    candidates={candidates}
                    busy={participantsBusy}
                    error={participantsError}
                    onAdd={addParticipant}
                    onRemove={removeParticipant}
                    onLeave={leave}
                />
            )}

            <NewInternalConversationModal
                open={newOpen}
                onOpenChange={(open) => {
                    setNewOpen(open);
                    if (!open) setCreateError(null);
                }}
                actors={newCandidates}
                names={names}
                creating={creating}
                error={createError}
                onCreate={startConversation}
            />
        </section>
    );
}
