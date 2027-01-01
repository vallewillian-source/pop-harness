import { useEffect, useMemo, useRef, useState } from "react";
import { useLocation, useNavigate } from "react-router-dom";
import {
    IconCheck,
    IconUsers,
    SofaAvatar,
    SofaAvatarGroup,
    SofaButton,
    SofaErrorState,
    SofaTag,
} from "@sofacoding/sofa-ui";
import type { ConversationMessage as Message } from "../../api/conversation";
import { uploadInternalConversationFile } from "../../api/conversationFiles";
import type { InternalMessage } from "../../api/internalChat";
import { useI18n } from "../../i18n";
import { formatTime } from "../../i18n/format";
import { audioSession } from "../../media/audioSession";
import type { AttachmentUploadHandler } from "../../components/inbox/AttachmentQueue";
import { ConversationComposer } from "../../components/inbox/ConversationComposer";
import { composerFocusRequested } from "../../components/inbox/conversationData";
import { ConversationMessage as ConversationMessageView } from "../../components/inbox/ConversationMessage";
import { ConversationSkeleton, InboxFeedBanner } from "../../components/inbox/InboxStates";
import { InternalParticipantsDrawer } from "../../components/inbox/InternalParticipantsDrawer";
import { useInternalInbox } from "../../components/inbox/internalInbox";
import { useMessageJump } from "../../components/inbox/message/useMessageJump";
import { useDraftReply } from "../../components/inbox/useDrafts";
import {
    actorLabel,
    conversationTitle,
    isGroup,
    participantSummaryIds,
    type InternalNames,
    type InternalSystemEvent,
} from "../../components/internal/internalData";
import { InternalUnavailable } from "../../components/internal/InternalChatStates";
import { targetFromMessage } from "../../replies/replyTarget";
import type {
    MessageReply,
    ReplyFields,
    ReplySummaryContext,
    ReplyTarget,
} from "../../replies/types";
import "../../styles/audio-attachment.css";
import "../../styles/internal.css";
import "../../styles/inbox-reply.css";

type Entry =
    | { key: string; at: number; kind: "message"; message: InternalMessage }
    | { key: string; at: number; kind: "system"; system: InternalSystemEvent };

function entriesOf(
    messages: readonly InternalMessage[],
    systemEvents: readonly InternalSystemEvent[],
): Entry[] {
    const entries: Entry[] = messages.map((message) => ({
        key: `message:${message.id}`,
        at: message.created_at,
        kind: "message",
        message,
    }));
    for (const system of systemEvents) {
        entries.push({ key: `system:${system.key}`, at: system.at, kind: "system", system });
    }
    return entries.sort((left, right) => {
        if (left.at !== right.at) return left.at - right.at;
        return left.key < right.key ? -1 : left.key > right.key ? 1 : 0;
    });
}

type InternalChatMessage = Message & ReplyFields & { channel?: string | null };

function asConversationMessage(message: InternalMessage): InternalChatMessage {
    return {
        id: message.id,
        org_id: message.org_id,
        conversation_id: message.conversation_id,
        channel: message.channel,
        direction: "out",
        role: "",
        origin: "human",
        author_id: message.author_id,
        author_name: message.author_name,
        text: message.text,
        attachments: message.attachments ?? null,
        turn_id: null,
        created_at: message.created_at,
        can_reply: message.can_reply,
        reply: message.reply ?? null,
    };
}

function dividerMessageId(
    messages: readonly InternalMessage[],
    unread: number,
    selfId: string | null,
): string | undefined {
    if (unread <= 0) return undefined;
    let seen = 0;
    for (let index = messages.length - 1; index >= 0; index -= 1) {
        const message = messages[index];
        if (message === undefined) continue;
        if (selfId !== null && message.author_id === selfId) continue;
        seen += 1;
        if (seen >= unread) return message.id;
    }
    return undefined;
}

function systemText(
    system: InternalSystemEvent,
    names: InternalNames,
    t: ReturnType<typeof useI18n>["translate"],
): string {
    const actor = actorLabel(system.actorId, names);
    const member = actorLabel(system.memberId, names);
    if (system.kind === "added") {
        return t("internal.systemAddedParticipant", { actor, member });
    }
    if (system.kind === "removed") {
        return t("internal.systemRemovedParticipant", { actor, member });
    }
    return t("internal.systemLeftGroup", { member });
}

export function InternalChat() {
    const navigate = useNavigate();
    const location = useLocation();
    const focusComposer = composerFocusRequested(location.state);
    const { translate: t } = useI18n();
    const inbox = useInternalInbox();
    const conversation = inbox.selected;
    const selectedId = inbox.selectedId;
    const [openUnread, setOpenUnread] = useState<Record<string, number>>({});
    const [uploaded, setUploaded] = useState<InternalMessage[]>([]);
    const draftKey = conversation === null ? null : `internal:${conversation.id}`;
    const { setReply } = useDraftReply(draftKey);
    const replyContext = useMemo<ReplySummaryContext>(
        () => ({ currentMemberId: inbox.selfId, isOwnerPersonalLine: false }),
        [inbox.selfId],
    );

    useEffect(() => {
        if (selectedId === null) return;
        const count = inbox.unread[selectedId];
        if (count === undefined) return;
        setOpenUnread((previous) =>
            previous[selectedId] === undefined
                ? { ...previous, [selectedId]: count }
                : previous,
        );
    }, [selectedId, inbox.unread]);

    useEffect(() => {
        setUploaded([]);
    }, [selectedId]);

    useEffect(() => {
        return () => {
            audioSession.stopAll();
        };
    }, [selectedId]);

    const allMessages = useMemo(() => {
        const seen = new Set(inbox.messages.map((message) => message.id));
        const extra = uploaded.filter(
            (message) =>
                message.conversation_id === selectedId && !seen.has(message.id),
        );
        return extra.length === 0 ? inbox.messages : [...inbox.messages, ...extra];
    }, [inbox.messages, selectedId, uploaded]);

    useEffect(() => {
        if (selectedId === null) return;
        const onKeyDown = (event: globalThis.KeyboardEvent) => {
            if (!event.altKey || event.ctrlKey || event.metaKey) return;
            const key = typeof event.key === "string" ? event.key.toLowerCase() : "";
            if (event.code !== "KeyR" && key !== "r") return;
            if (event.defaultPrevented) return;
            const active = document.activeElement as HTMLElement | null;
            const focusedRow =
                active !== null && typeof active.closest === "function"
                    ? active.closest("[data-message-id]")
                    : null;
            const focusedId = focusedRow?.getAttribute("data-message-id") ?? null;
            let chosen: InternalMessage | null = null;
            if (focusedId !== null) {
                const focused = allMessages.find((message) => message.id === focusedId) ?? null;
                if (focused === null || focused.can_reply !== true) return;
                chosen = focused;
            } else {
                for (let index = allMessages.length - 1; index >= 0; index -= 1) {
                    const candidate = allMessages[index];
                    if (candidate === undefined) continue;
                    if (inbox.selfId !== null && candidate.author_id === inbox.selfId) continue;
                    if (candidate.can_reply !== true) continue;
                    chosen = candidate;
                    break;
                }
            }
            if (chosen === null) return;
            event.preventDefault();
            const fallback =
                chosen.author_name?.trim() ??
                (chosen.author_id === null ? "" : actorLabel(chosen.author_id, inbox.names));
            setReply(
                targetFromMessage(asConversationMessage(chosen), {
                    fallbackAuthorName: fallback,
                }),
            );
        };
        window.addEventListener("keydown", onKeyDown);
        return () => window.removeEventListener("keydown", onKeyDown);
    }, [allMessages, inbox.names, inbox.selfId, selectedId, setReply]);

    const uploadFile: AttachmentUploadHandler = async (request) => {
        if (conversation === null) return;
        const message = await uploadInternalConversationFile({
            orgId: inbox.orgId,
            conversationId: conversation.id,
            file: request.file,
            clientMessageId: request.clientMessageId,
            caption: request.caption,
            ...(request.replyToMessageId === undefined
                ? {}
                : { replyToMessageId: request.replyToMessageId }),
            onProgress: request.onProgress,
            signal: request.signal,
        });
        setUploaded((previous) =>
            previous.some((item) => item.id === message.id)
                ? previous
                : [...previous, message],
        );
    };

    if (conversation === null) {
        if (inbox.selectedId !== null && inbox.listLoading) {
            return (
                <section className="poph-inbox poph-conv poph-internal-conv">
                    <ConversationSkeleton />
                </section>
            );
        }
        if (inbox.selectedId !== null && inbox.listError === null) {
            return (
                <section className="poph-inbox poph-conv poph-internal-conv">
                    <InternalUnavailable onBack={() => navigate(inbox.listPath)} />
                </section>
            );
        }
        return (
            <div className="poph-inbox-workspace__empty">
                <p className="poph-inbox-workspace__empty-title">
                    {t("internal.selectConversationTitle")}
                </p>
                <p className="poph-inbox-workspace__empty-description">
                    {t("internal.selectConversationDescription")}
                </p>
            </div>
        );
    }

    const group = isGroup(conversation);
    const title = conversationTitle(
        conversation,
        inbox.names,
        inbox.selfId,
        t("internal.groupFallback"),
    );
    const summaryIds = participantSummaryIds(conversation, inbox.selfId);
    const summaryNames = summaryIds.map((actorId) => actorLabel(actorId, inbox.names)).join(", ");
    const summaryMore = conversation.participants.length > summaryIds.length ? "…" : "";
    const count =
        conversation.participants.length === 1
            ? t("internal.participantsCountOne", { count: conversation.participants.length })
            : t("internal.participantsCountMany", { count: conversation.participants.length });
    const members = conversation.participants.map((participant) => ({
        name: actorLabel(participant.actor_id, inbox.names),
        identity: "members" as const,
    }));
    const unread = openUnread[conversation.id] ?? 0;
    const dividerId = dividerMessageId(allMessages, unread, inbox.selfId);
    const entries = entriesOf(allMessages, inbox.systemEvents[conversation.id] ?? []);

    return (
        <section className="poph-inbox poph-conv poph-internal-conv" aria-label={title}>
            <InboxFeedBanner status={inbox.feedStatus} onReconnect={inbox.reconnectFeed} />

            <header className="poph-conv-head poph-internal-conv__head">
                <div className="poph-conv-head__identity">
                    {group ? (
                        <SofaAvatarGroup
                            className="poph-conv-head__avatar"
                            members={members}
                            max={3}
                            size={36}
                            label={title}
                        />
                    ) : (
                        <SofaAvatar
                            className="poph-conv-head__avatar"
                            name={title}
                            size={36}
                            identity="members"
                        />
                    )}
                    <div className="poph-conv-head__texts">
                        <div className="poph-conv-head__titleline">
                            <h1 className="poph-conv-head__title">{title}</h1>
                            <SofaTag tier="quiet" className="poph-conv-head__tag">
                                {group ? t("internal.groupTag") : t("internal.directTag")}
                            </SofaTag>
                        </div>
                        <p className="poph-conv-head__subtitle">
                            {summaryNames}
                            {summaryMore} · {count}
                        </p>
                    </div>
                </div>
                <div className="poph-conv-head__actions">
                    <SofaButton
                        variant="secondary"
                        size="sm"
                        icon={<IconUsers size={14} aria-hidden="true" />}
                        onClick={() => inbox.setDrawerOpen(true)}
                    >
                        {t("internal.participantsButton")}
                    </SofaButton>
                    <SofaButton
                        variant="subtle"
                        size="sm"
                        icon={<IconCheck size={14} aria-hidden="true" />}
                        loading={inbox.markingRead}
                        disabled={inbox.messagesLoading || inbox.messages.length === 0}
                        onClick={inbox.markRead}
                    >
                        {t("internal.markAsRead")}
                    </SofaButton>
                </div>
            </header>

            {inbox.readError !== null && (
                <p className="poph-internal-conv__error" role="alert">
                    {inbox.readError}
                </p>
            )}

            <InternalTimeline
                messages={allMessages}
                systemEvents={inbox.systemEvents[conversation.id] ?? []}
                entries={entries}
                dividerId={dividerId}
                names={inbox.names}
                unread={unread}
                loading={inbox.messagesLoading}
                failed={inbox.messagesFailed}
                onRetry={inbox.reloadMessages}
                replyContext={replyContext}
                onReply={setReply}
            />

            <ConversationComposer
                canReply={inbox.canWrite}
                closed={false}
                autoFocus={focusComposer}
                aiActive={false}
                actorName={inbox.selfName}
                sending={inbox.sending}
                error={inbox.sendError}
                conflict={false}
                onReload={inbox.reloadMessages}
                label={t("internal.composerLabel")}
                placeholder={t("internal.composerPlaceholder", { name: title })}
                hint={t("internal.composerHint")}
                readOnlyHint={t("internal.readOnly")}
                replyContext={replyContext}
                draftKey={`internal:${conversation.id}`}
                channel="internal"
                onSend={inbox.send}
                onUploadFile={uploadFile}
            />

            <InternalParticipantsDrawer
                open={inbox.drawerOpen}
                onOpenChange={inbox.setDrawerOpen}
                conversation={conversation}
                names={inbox.names}
                memberDepartments={inbox.memberDepartments}
                departmentNames={inbox.departmentNames}
                selfId={inbox.selfId}
                canWrite={inbox.canWrite}
                canRemove={inbox.manager || conversation.created_by === inbox.selfId}
                candidates={inbox.candidates}
                busy={inbox.participantsBusy}
                error={inbox.participantsError}
                onAdd={inbox.addParticipant}
                onRemove={inbox.removeParticipant}
                onLeave={inbox.leave}
            />
        </section>
    );
}

function InternalTimeline({
    messages,
    systemEvents,
    entries,
    dividerId,
    names,
    unread,
    loading,
    failed,
    onRetry,
    replyContext,
    onReply,
}: {
    messages: InternalMessage[];
    systemEvents: InternalSystemEvent[];
    entries: Entry[];
    dividerId: string | undefined;
    names: InternalNames;
    unread: number;
    loading: boolean;
    failed: boolean;
    onRetry: () => void;
    replyContext: ReplySummaryContext;
    onReply: (target: ReplyTarget) => void;
}) {
    const { translate: t } = useI18n();
    const scroller = useRef<HTMLDivElement | null>(null);
    const nearBottom = useRef(true);
    const initialised = useRef(false);
    const lastCount = useRef(0);
    const { jumpTo, notice, activeRef } = useMessageJump(scroller);

    useEffect(() => {
        const element = scroller.current;
        if (element === null) return;
        if (!initialised.current) {
            initialised.current = true;
            if (dividerId !== undefined) {
                const divider = element.querySelector(".poph-conv-divider");
                divider?.scrollIntoView?.({ block: "center" });
            } else {
                element.scrollTop = element.scrollHeight;
            }
            lastCount.current = entries.length;
            return;
        }
        if (activeRef.current) {
            lastCount.current = entries.length;
            return;
        }
        if (entries.length > lastCount.current && nearBottom.current) {
            element.scrollTop = element.scrollHeight;
        }
        lastCount.current = entries.length;
    }, [messages.length, systemEvents.length, entries.length, dividerId, activeRef]);

    const jumpToReply = (reply: MessageReply) => {
        nearBottom.current = false;
        jumpTo(reply);
    };

    if (loading && messages.length === 0) {
        return <ConversationSkeleton />;
    }

    if (failed && messages.length === 0) {
        return (
            <div className="poph-conv-error">
                <SofaErrorState
                    title={t("internal.errorTitle")}
                    description={t("internal.errorDescription")}
                    retry={{ label: t("internal.retry"), onClick: onRetry }}
                />
            </div>
        );
    }

    if (entries.length === 0) {
        return <p className="poph-conv-empty">{t("internal.noMessages")}</p>;
    }

    return (
        <div
            className="poph-conv-scroll"
            ref={scroller}
            onScroll={() => {
                const element = scroller.current;
                if (element === null) return;
                nearBottom.current =
                    element.scrollHeight - element.scrollTop - element.clientHeight < 120;
            }}
        >
            <ol className="poph-conv-timeline" aria-label={t("internal.composerLabel")}>
                {entries.map((entry) => (
                    <FragmentEntry
                        key={entry.key}
                        entry={entry}
                        dividerId={dividerId}
                        names={names}
                        unread={unread}
                        replyContext={replyContext}
                        onReply={onReply}
                        onJump={jumpToReply}
                    />
                ))}
            </ol>
            {notice !== null && (
                <p className="poph-reply-notice" role="status" aria-live="polite">
                    {notice}
                </p>
            )}
        </div>
    );
}

function FragmentEntry({
    entry,
    dividerId,
    names,
    unread,
    replyContext,
    onReply,
    onJump,
}: {
    entry: Entry;
    dividerId: string | undefined;
    names: InternalNames;
    unread: number;
    replyContext: ReplySummaryContext;
    onReply: (target: ReplyTarget) => void;
    onJump: (reply: MessageReply) => void;
}) {
    const { translate: t } = useI18n();
    if (entry.kind === "system") {
        return (
            <li className="poph-internal-system">
                <span>{systemText(entry.system, names, t)}</span>
                <time className="poph-internal-system__time">{formatTime(entry.at)}</time>
            </li>
        );
    }
    return (
        <>
            {entry.message.id === dividerId && (
                <li className="poph-conv-divider" role="separator">
                    {t("internal.unreadDivider", { count: unread })}
                </li>
            )}
            <ConversationMessageView
                message={asConversationMessage(entry.message)}
                orgId={entry.message.org_id}
                conversationId={entry.message.conversation_id}
                clientName=""
                agentName=""
                actorName={
                    entry.message.author_id === null
                        ? "?"
                        : actorLabel(entry.message.author_id, names)
                }
                replyContext={replyContext}
                onReply={onReply}
                onJump={onJump}
                showActions
            />
        </>
    );
}
