import { IconPlus, SofaButton, SofaSkeleton, SofaTag } from "@sofacoding/sofa-ui";
import type { TestConversation } from "../../../api/testChat";
import { useI18n } from "../../../i18n";
import { conversationStamp, relativeTime } from "./helpers";

export type ConversationListProps = {
    conversations: TestConversation[];
    activeId: string | null;
    previews: Record<string, string | null>;
    loading: boolean;
    error: string | null;
    creating: boolean;
    nextCursor: string | null;
    onSelect: (id: string) => void;
    onCreate: () => void;
    onRetry: () => void;
    onLoadMore: () => void;
};

export function ConversationList({
    conversations,
    activeId,
    previews,
    loading,
    error,
    creating,
    nextCursor,
    onSelect,
    onCreate,
    onRetry,
    onLoadMore,
}: ConversationListProps) {
    const { translate, locale, formatNumber } = useI18n();
    const now = Date.now();

    return (
        <aside className="poph-tst__list" aria-label={translate("agentTestTab.listLabel")}>
            <SofaButton
                variant="primary"
                size="sm"
                fullWidth
                className="poph-tst__new"
                icon={<IconPlus size={14} aria-hidden="true" />}
                loading={creating}
                onClick={onCreate}
            >
                {translate("agentTestTab.newConversation")}
            </SofaButton>

            {loading && conversations.length === 0 ? (
                <div className="poph-tst__list-loading" aria-busy="true">
                    <SofaSkeleton lines={4} />
                </div>
            ) : error !== null && conversations.length === 0 ? (
                <div className="poph-tst__list-error" role="alert">
                    <p className="poph-tst__list-error-title">
                        {translate("agentTestTab.loadErrorTitle")}
                    </p>
                    <p className="poph-tst__list-error-body">{error}</p>
                    <SofaButton variant="secondary" size="sm" onClick={onRetry}>
                        {translate("testChat.retry")}
                    </SofaButton>
                </div>
            ) : conversations.length === 0 ? (
                <p className="poph-tst__list-empty">{translate("agentTestTab.listEmpty")}</p>
            ) : (
                <ul className="poph-tst__conversations">
                    {conversations.map((conversation) => {
                        const selected = conversation.id === activeId;
                        const preview =
                            previews[conversation.id] ??
                            (conversation.summary !== null && conversation.summary.trim() !== ""
                                ? conversation.summary.trim()
                                : conversation.message_count > 0
                                  ? conversation.message_count === 1
                                      ? translate("agentTestTab.metaOne", {
                                            date: conversationStamp(conversation.created_at, locale),
                                        })
                                      : translate("agentTestTab.metaMany", {
                                            date: conversationStamp(conversation.created_at, locale),
                                            count: formatNumber(conversation.message_count),
                                        })
                                  : translate("agentTestTab.noPreview"));
                        const transferred = conversation.status === "transferred";
                        return (
                            <li key={conversation.id}>
                                <button
                                    type="button"
                                    className={
                                        selected
                                            ? "poph-tst__conversation poph-tst__conversation--active"
                                            : "poph-tst__conversation"
                                    }
                                    aria-current={selected ? "true" : undefined}
                                    onClick={() => onSelect(conversation.id)}
                                >
                                    <span className="poph-tst__conversation-top">
                                        <span className="poph-tst__conversation-title">
                                            {translate("agentTestTab.conversationTitle", {
                                                date: conversationStamp(
                                                    conversation.created_at,
                                                    locale,
                                                ),
                                            })}
                                        </span>
                                        <span className="poph-tst__conversation-time">
                                            {relativeTime(
                                                conversation.last_message_at ??
                                                    conversation.updated_at,
                                                now,
                                                translate,
                                            )}
                                        </span>
                                    </span>
                                    <span className="poph-tst__conversation-preview">
                                        {preview}
                                    </span>
                                    {transferred && (
                                        <SofaTag tier="quiet" className="poph-tst__conversation-tag">
                                            {translate("agentTestTab.badgeTransferred")}
                                        </SofaTag>
                                    )}
                                </button>
                            </li>
                        );
                    })}
                </ul>
            )}

            {nextCursor !== null && conversations.length > 0 && (
                <SofaButton
                    variant="subtle"
                    size="sm"
                    className="poph-tst__more"
                    onClick={onLoadMore}
                >
                    {translate("testChat.loadMore")}
                </SofaButton>
            )}
        </aside>
    );
}
