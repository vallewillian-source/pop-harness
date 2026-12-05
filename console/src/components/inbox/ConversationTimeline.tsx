import { Fragment, useEffect, useRef } from "react";
import { SofaButton, SofaErrorState, SofaSkeleton } from "@sofacoding/sofa-ui";
import type { ConversationMessage as Message } from "../../api/conversation";
import { useI18n } from "../../i18n";
import { messageSide, unreadDividerIndex } from "./conversationData";
import { ConversationMessage, StreamingMessage, SystemEvent } from "./ConversationMessage";

export type ConversationTimelineProps = {
    orgId: string;
    conversationId: string;
    messages: Message[];
    loading: boolean;
    error: unknown;
    onRetry: () => void;
    hasMore: boolean;
    loadingMore: boolean;
    onLoadMore: () => void;
    unread: number;
    streaming: { agentName: string; tools: string[] } | null;
    names: { client: string; agent: string; actor: string };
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
    streaming,
    names,
}: ConversationTimelineProps) {
    const { translate: t } = useI18n();
    const tail = useRef<HTMLDivElement | null>(null);
    const divider = unreadDividerIndex(messages, unread);

    useEffect(() => {
        const element = tail.current;
        if (element === null) return;
        element.scrollIntoView({ block: "end" });
    }, [messages.length, streaming]);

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
        <div className="poph-conv-scroll">
            <ol
                className="poph-conv-timeline"
                aria-label={t("conversation.historyLabel")}
            >
                {messages.map((message, index) => (
                    <Fragment key={message.id}>
                        {index === divider && (
                            <li className="poph-conv-divider" role="separator">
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
                            />
                        )}
                    </Fragment>
                ))}
                {streaming !== null && (
                    <StreamingMessage agentName={streaming.agentName} tools={streaming.tools} />
                )}
            </ol>
            <div ref={tail} />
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
