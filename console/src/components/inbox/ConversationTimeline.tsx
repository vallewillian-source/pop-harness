import { Fragment, useCallback, useEffect, useMemo, useRef } from "react";
import { SofaButton, SofaErrorState, SofaSkeleton } from "@sofacoding/sofa-ui";
import type { MessageAvatarVersions } from "../../api/avatars";
import type { ConversationMessage as Message } from "../../api/conversation";
import { useI18n } from "../../i18n";
import { messageSide, unreadDividerIndex } from "./conversationData";
import {
    ConversationMessage,
    StreamingMessage,
    SystemEvent,
    type MessageReactionControls,
} from "./ConversationMessage";
import type { ReactionErrorState } from "./reactions/useReactions";
import { useMessageJump } from "./message/useMessageJump";
import type { MessageReply, ReplyFields, ReplySummaryContext, ReplyTarget } from "../../replies/types";

export type TimelineReactionControls = {
    onChoose: (messageId: string, emoji: string) => void;
    onRetry: (messageId: string) => void;
    errorFor: (messageId: string) => ReactionErrorState | null;
    pendingFor: (messageId: string) => boolean;
};

const NEAR_BOTTOM_PX = 120;

export type ConversationTimelineProps = {
    orgId: string;
    conversationId: string;
    messages: Array<Message & ReplyFields>;
    loading: boolean;
    error: unknown;
    onRetry: () => void;
    hasMore: boolean;
    loadingMore: boolean;
    onLoadMore: () => void;
    unread: number;
    unreadMarker: string | null;
    viewerId: string | null;
    channel: string | null;
    avatarVersions?: MessageAvatarVersions;
    agentAvatar?: {
        agentId: string | null;
        avatarVersion: string | null;
        borderColor: string | null;
    };
    streaming: { agentName: string; tools: string[] } | null;
    names: { client: string; agent: string; actor: string };
    reactions?: TimelineReactionControls;
    isOwnerPersonalLine?: boolean;
    onReply?: (target: ReplyTarget) => void;
};

export function ConversationTimeline({
    orgId,
    conversationId,
    messages,
    loading,
    error,
    onRetry,
    hasMore,
    loadingMore,
    onLoadMore,
    unread,
    unreadMarker,
    viewerId,
    channel,
    avatarVersions,
    agentAvatar,
    streaming,
    names,
    reactions,
    isOwnerPersonalLine = false,
    onReply,
}: ConversationTimelineProps) {
    const { translate: t } = useI18n();
    const scroller = useRef<HTMLDivElement | null>(null);
    const divider = useRef<HTMLLIElement | null>(null);
    const nearBottom = useRef(true);
    const initialised = useRef(false);
    const lastCount = useRef(0);
    const dividerIndex = unreadDividerIndex(messages, unreadMarker, unread, viewerId);
    const { jumpTo, notice, activeRef } = useMessageJump(scroller);
    const replyContext = useMemo<ReplySummaryContext>(
        () => ({ currentMemberId: viewerId, isOwnerPersonalLine }),
        [viewerId, isOwnerPersonalLine],
    );
    const jumpToReply = useCallback(
        (reply: MessageReply) => {
            nearBottom.current = false;
            jumpTo(reply);
        },
        [jumpTo],
    );

    useEffect(() => {
        initialised.current = false;
        nearBottom.current = true;
        lastCount.current = 0;
        divider.current = null;
    }, [conversationId]);

    useEffect(() => {
        const element = scroller.current;
        if (element === null) return;
        if (!initialised.current) {
            if (loading) return;
            initialised.current = true;
            if (dividerIndex >= 0 && divider.current !== null) {
                divider.current.scrollIntoView?.({ block: "center" });
            } else {
                element.scrollTop = element.scrollHeight;
            }
            lastCount.current = messages.length;
            return;
        }
        if (activeRef.current) {
            lastCount.current = messages.length;
            return;
        }
        if (messages.length > lastCount.current && nearBottom.current) {
            element.scrollTop = element.scrollHeight;
        }
        lastCount.current = messages.length;
    }, [messages.length, loading, dividerIndex, streaming, activeRef]);

    if (loading && messages.length === 0) {
        return (
            <div className="poph-conv-loading" aria-busy="true" aria-label={t("conversation.loadingHistory")}>
                {[0, 1, 2, 3].map((row) => (
                    <div
                        className={`poph-conv-loading__row ${row % 2 === 0 ? "poph-conv-loading__row--in" : "poph-conv-loading__row--out"}`}
                        key={row}
                    >
                        <SofaSkeleton width="72%" height={row % 2 === 0 ? 54 : 42} radius="10px" />
                    </div>
                ))}
            </div>
        );
    }

    if (error !== null && messages.length === 0) {
        return (
            <div className="poph-conv-error">
                <SofaErrorState
                    title={t("conversation.historyError")}
                    retry={{ label: t("inbox.retry"), onClick: onRetry }}
                />
            </div>
        );
    }

    if (messages.length === 0 && streaming === null) {
        return <p className="poph-conv-empty">{t("conversation.historyEmpty")}</p>;
    }

    return (
        <div
            className="poph-conv-scroll"
            ref={scroller}
            onScroll={() => {
                const element = scroller.current;
                if (element === null) return;
                nearBottom.current =
                    element.scrollHeight - element.scrollTop - element.clientHeight <
                    NEAR_BOTTOM_PX;
            }}
        >
            <ol
                className="poph-conv-timeline"
                aria-label={t("conversation.historyLabel")}
            >
                {messages.map((message, index) => (
                    <Fragment key={message.id}>
                        {index === dividerIndex && (
                            <li
                                className="poph-conv-divider"
                                role="separator"
                                ref={index === dividerIndex ? divider : undefined}
                            >
                                {t("conversation.unreadDivider", { count: unread })}
                            </li>
                        )}
                        {messageSide(message) === "system" ? (
                            <SystemEvent message={message} />
                        ) : (
                            <ConversationMessage
                                message={message}
                                orgId={orgId}
                                conversationId={conversationId}
                                clientName={names.client}
                                agentName={names.agent}
                                actorName={names.actor}
                                channel={channel}
                                avatarVersions={avatarVersions}
                                agentId={agentAvatar?.agentId}
                                agentAvatarVersion={agentAvatar?.avatarVersion}
                                agentAvatarBorderColor={agentAvatar?.borderColor}
                                reactions={
                                    reactions === undefined
                                        ? undefined
                                        : {
                                              onChoose: reactions.onChoose,
                                              onRetry: reactions.onRetry,
                                              error: reactions.errorFor(message.id),
                                              pending: reactions.pendingFor(message.id),
                                          } satisfies MessageReactionControls
                                }
                                replyContext={replyContext}
                                onReply={onReply}
                                onJump={jumpToReply}
                            />
                        )}
                    </Fragment>
                ))}
                {streaming !== null && (
                    <StreamingMessage
                        agentName={streaming.agentName}
                        tools={streaming.tools}
                        orgId={orgId}
                        agentId={agentAvatar?.agentId}
                        agentAvatarVersion={agentAvatar?.avatarVersion}
                        agentAvatarBorderColor={agentAvatar?.borderColor}
                    />
                )}
            </ol>
            {notice !== null && (
                <p className="poph-reply-notice" role="status" aria-live="polite">
                    {notice}
                </p>
            )}
            {hasMore && (
                <div className="poph-conv-more">
                    <SofaButton
                        variant="subtle"
                        size="sm"
                        loading={loadingMore}
                        onClick={onLoadMore}
                    >
                        {t("conversation.loadMoreMessages")}
                    </SofaButton>
                </div>
            )}
        </div>
    );
}
