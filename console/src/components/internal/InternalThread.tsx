import { useEffect, useRef } from "react";
import {
    IconArrowLeft,
    IconCheck,
    IconUsers,
    SofaAvatar,
    SofaAvatarGroup,
    SofaButton,
    SofaErrorState,
    SofaIconButton,
    SofaSkeleton,
    SofaTag,
} from "@sofacoding/sofa-ui";
import type { InternalConversation, InternalMessage } from "../../api/internalChat";
import { useI18n } from "../../i18n";
import { formatDate, formatTime } from "../../i18n/format";
import { InternalComposer } from "./InternalComposer";
import {
    actorLabel,
    conversationTitle,
    isGroup,
    participantIds,
    participantSummaryIds,
    type InternalNames,
    type InternalSystemEvent,
} from "./internalData";

export type InternalThreadProps = {
    conversation: InternalConversation;
    messages: InternalMessage[];
    systemEvents: InternalSystemEvent[];
    names: InternalNames;
    selfId: string | null;
    loading: boolean;
    failed: boolean;
    unread: number;
    sending: boolean;
    draft: string;
    sendError: string | null;
    readError: string | null;
    markingRead: boolean;
    canWrite: boolean;
    onDraftChange: (value: string) => void;
    onSend: () => void;
    onMarkRead: () => void;
    onOpenParticipants: () => void;
    onBack: () => void;
    onRetry: () => void;
};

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

export function InternalThread({
    conversation,
    messages,
    systemEvents,
    names,
    selfId,
    loading,
    failed,
    unread,
    sending,
    draft,
    sendError,
    readError,
    markingRead,
    canWrite,
    onDraftChange,
    onSend,
    onMarkRead,
    onOpenParticipants,
    onBack,
    onRetry,
}: InternalThreadProps) {
    const { translate: t } = useI18n();
    const group = isGroup(conversation);
    const title = conversationTitle(conversation, names, selfId, t("internal.groupFallback"));
    const summaryIds = participantSummaryIds(conversation, selfId);
    const summaryNames = summaryIds.map((actorId) => actorLabel(actorId, names)).join(", ");
    const summaryMore = conversation.participants.length > summaryIds.length ? "…" : "";
    const count =
        conversation.participants.length === 1
            ? t("internal.participantsCountOne", { count: conversation.participants.length })
            : t("internal.participantsCountMany", { count: conversation.participants.length });
    const members = participantIds(conversation).map((actorId) => ({
        name: actorLabel(actorId, names),
        identity: "members" as const,
    }));
    const dividerMessageId =
        unread > 0 && unread <= messages.length ? messages[messages.length - unread]?.id : undefined;
    const entries = entriesOf(messages, systemEvents);
    const timeline = useRef<HTMLDivElement | null>(null);

    useEffect(() => {
        const node = timeline.current;
        if (node === null) return;
        node.scrollTop = node.scrollHeight;
    }, [conversation.id, messages.length, systemEvents.length]);

    let previousDay = "";

    return (
        <section className="poph-internal-thread" aria-label={title}>
            <header className="poph-internal-thread__head">
                <SofaIconButton
                    className="poph-internal-thread__back"
                    label={t("internal.backToList")}
                    size={32}
                    onClick={onBack}
                >
                    <IconArrowLeft size={16} aria-hidden="true" />
                </SofaIconButton>
                {group ? (
                    <SofaAvatarGroup
                        className="poph-internal-thread__avatar"
                        members={members}
                        max={2}
                        size={28}
                        label={title}
                    />
                ) : (
                    <SofaAvatar
                        className="poph-internal-thread__avatar"
                        name={title}
                        size={40}
                        identity="members"
                    />
                )}
                <div className="poph-internal-thread__titles">
                    <div className="poph-internal-thread__titleline">
                        <h2 className="poph-internal-thread__title">{title}</h2>
                        <SofaTag tier="quiet">
                            {group ? t("internal.groupTag") : t("internal.directTag")}
                        </SofaTag>
                    </div>
                    <p className="poph-internal-thread__summary">
                        {summaryNames}
                        {summaryMore} · {count}
                    </p>
                </div>
                <div className="poph-internal-thread__actions">
                    <SofaButton
                        variant="secondary"
                        size="sm"
                        icon={<IconUsers size={14} aria-hidden="true" />}
                        onClick={onOpenParticipants}
                    >
                        {t("internal.participantsButton")}
                    </SofaButton>
                    <SofaButton
                        variant="subtle"
                        size="sm"
                        icon={<IconCheck size={14} aria-hidden="true" />}
                        loading={markingRead}
                        disabled={loading || messages.length === 0 || markingRead}
                        onClick={onMarkRead}
                    >
                        {t("internal.markAsRead")}
                    </SofaButton>
                </div>
            </header>
            {readError !== null && (
                <p className="poph-internal-thread__error" role="alert">
                    {readError}
                </p>
            )}

            <div className="poph-internal-thread__timeline" ref={timeline}>
                {loading ? (
                    <div className="poph-internal-thread__loading" aria-busy="true">
                        <SofaSkeleton width="42%" height={48} radius="10px" />
                        <SofaSkeleton width="52%" height={40} radius="10px" />
                        <SofaSkeleton width="38%" height={56} radius="10px" />
                        <SofaSkeleton width="46%" height={44} radius="10px" />
                    </div>
                ) : failed ? (
                    <SofaErrorState
                        title={t("internal.errorTitle")}
                        description={t("internal.errorDescription")}
                        retry={{ label: t("internal.retry"), onClick: onRetry }}
                    />
                ) : entries.length === 0 ? (
                    <p className="poph-internal-thread__quiet">{t("internal.noMessages")}</p>
                ) : (
                    entries.map((entry) => {
                        const day = new Date(entry.at).toDateString();
                        const divider = day !== previousDay;
                        previousDay = day;
                        return (
                            <div key={entry.key}>
                                {divider && (
                                    <p className="poph-internal-thread__day">{formatDate(entry.at)}</p>
                                )}
                                {entry.kind === "system" ? (
                                    <div className="poph-internal-thread__system">
                                        <span>{systemText(entry.system, names, t)}</span>
                                        <span className="poph-internal-thread__system-time">
                                            {formatTime(entry.at)}
                                        </span>
                                    </div>
                                ) : (
                                    <>
                                        {entry.message.id === dividerMessageId && (
                                            <p className="poph-internal-thread__divider">
                                                {t("internal.unreadDivider", { count: unread })}
                                            </p>
                                        )}
                                        <MessageRow
                                            message={entry.message}
                                            own={selfId !== null && entry.message.author_id === selfId}
                                            names={names}
                                        />
                                    </>
                                )}
                            </div>
                        );
                    })
                )}
            </div>

            <InternalComposer
                value={draft}
                sending={sending}
                readOnly={!canWrite}
                placeholder={t("internal.composerPlaceholder", { name: title })}
                error={sendError}
                onChange={onDraftChange}
                onSend={onSend}
            />
        </section>
    );
}

function MessageRow({
    message,
    own,
    names,
}: {
    message: InternalMessage;
    own: boolean;
    names: InternalNames;
}) {
    const { translate: t } = useI18n();
    const author =
        message.author_name?.trim() ??
        (message.author_id === null ? "?" : actorLabel(message.author_id, names));
    return (
        <article
            className={`poph-internal-bubble${own ? " poph-internal-bubble--own" : ""}`}
            data-message-id={message.id}
        >
            <header className="poph-internal-bubble__head">
                <span className="poph-internal-bubble__author">{author}</span>
                {own && <SofaTag tier="quiet">{t("internal.youTag")}</SofaTag>}
                <span className="poph-internal-bubble__time">{formatTime(message.created_at)}</span>
            </header>
            <p className="poph-internal-bubble__text">{message.text}</p>
        </article>
    );
}

function systemText(
    system: InternalSystemEvent,
    names: InternalNames,
    t: (key: "internal.systemAddedParticipant" | "internal.systemRemovedParticipant" | "internal.systemLeftGroup", params?: Record<string, string | number>) => string,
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
