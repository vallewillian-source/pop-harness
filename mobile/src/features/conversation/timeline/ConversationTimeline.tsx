import { useCallback, useEffect, useMemo, useRef } from "react";
import { FlatList, View } from "react-native";
import type { MessageAvatarVersions } from "@console/api/avatars";
import type { ConversationMessage as Message } from "@console/api/conversation";
import { messageSide } from "@console/components/inbox/conversationData";
import { targetFromMessage } from "@console/replies/replyTarget";
import type { ReplyTarget } from "@console/replies/types";
import { useI18n } from "../../../i18n";
import { IconRefresh } from "../../../icons";
import { radii, spacing, useTheme } from "../../../theme";
import { AppText, Button, EmptyState, Skeleton, Toast } from "../../../ui";
import type { OptimisticMessage } from "../control";
import { ReplyQuote } from "../reply/ReplyQuote";
import {
    useMessageJump,
    type JumpNoticeState,
} from "../reply/useMessageJump";
import {
    ConversationMessageItem,
    StreamingMessageRow,
    SystemEventRow,
    type ReplyConversationMessage,
} from "./ConversationMessage";
import {
    buildTimelineRows,
    type TimelineRow,
} from "./timelineRows";

type RenderRow =
    | TimelineRow
    | { kind: "streaming"; key: string }
    | { kind: "optimistic"; key: string; item: OptimisticMessage };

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
    optimistic?: readonly OptimisticMessage[];
    onRetryOptimistic?: (id: string) => void;
    isOwnerPersonalLine?: boolean;
    onReply?: (target: ReplyTarget) => void;
    onOpenSheet?: (message: ReplyConversationMessage) => void;
};

function noticeTextKey(state: JumpNoticeState): string {
    if (state === "otherConversation") return "conversation.reply.otherConversation";
    if (state === "otherChat") return "conversation.reply.otherChat";
    return "conversation.reply.missing";
}

function DaySeparator({ dayKey, label }: { dayKey: string; label: string }) {
    const { tokens } = useTheme();
    return (
        <View
            testID={`conversation-day-${dayKey}`}
            style={{
                width: "100%",
                flexDirection: "row",
                alignItems: "center",
                gap: spacing.md,
            }}
        >
            <View style={{ flex: 1, height: 1, backgroundColor: tokens.popLine }} />
            <AppText variant="labelCaps" tone="muted">
                {label}
            </AppText>
            <View style={{ flex: 1, height: 1, backgroundColor: tokens.popLine }} />
        </View>
    );
}

function UnreadDivider({ count }: { count: number }) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    return (
        <View
            testID="conversation-unread-divider"
            role="separator"
            style={{
                width: "100%",
                flexDirection: "row",
                alignItems: "center",
                gap: spacing.md,
            }}
        >
            <View style={{ flex: 1, height: 1, backgroundColor: tokens.pophAccentInk }} />
            <AppText
                variant="labelCaps"
                style={{ color: tokens.pophAccentInk, letterSpacing: 0.6 }}
            >
                {translate("conversation.unreadDivider", { count })}
            </AppText>
            <View style={{ flex: 1, height: 1, backgroundColor: tokens.pophAccentInk }} />
        </View>
    );
}

function OptimisticRow({
    item,
    onRetry,
    currentMemberId,
    isOwnerPersonalLine,
}: {
    item: OptimisticMessage;
    onRetry?: (id: string) => void;
    currentMemberId?: string | null;
    isOwnerPersonalLine?: boolean;
}) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const failed = item.status === "failed";
    return (
        <View
            testID={`conversation-composer-optimistic-${item.id}`}
            style={{ alignItems: "flex-end" }}
        >
            <View
                testID={`conversation-composer-optimistic-bubble-${item.id}`}
                style={{
                    maxWidth: "86%",
                    paddingVertical: spacing.md,
                    paddingHorizontal: spacing.lg,
                    borderRadius: radii.button,
                    backgroundColor: failed ? tokens.popDangerSoft : tokens.popSuccessSoft,
                    gap: item.reply ? spacing.sm : spacing.xs,
                    opacity: failed ? 1 : 0.72,
                }}
            >
                {item.reply ? (
                    <ReplyQuote
                        testID={`conversation-composer-optimistic-quote-${item.id}`}
                        reply={item.reply}
                        currentMemberId={currentMemberId ?? null}
                        isOwnerPersonalLine={isOwnerPersonalLine === true}
                    />
                ) : null}
                <AppText
                    testID={`conversation-composer-optimistic-text-${item.id}`}
                    variant="bodyMd"
                >
                    {item.text}
                </AppText>
                {failed ? (
                    <View style={{ flexDirection: "row", justifyContent: "flex-end" }}>
                        <Button
                            testID={`conversation-composer-retry-${item.id}`}
                            variant="secondary"
                            size="sm"
                            icon={<IconRefresh size={14} />}
                            onPress={() => onRetry?.(item.id)}
                        >
                            {translate("conversation.retrySend")}
                        </Button>
                    </View>
                ) : (
                    <AppText
                        testID={`conversation-composer-optimistic-status-${item.id}`}
                        variant="bodySm"
                        tone="muted"
                    >
                        {translate("conversation.sendingMessage")}
                    </AppText>
                )}
            </View>
        </View>
    );
}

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
    optimistic = [],
    onRetryOptimistic,
    isOwnerPersonalLine = false,
    onReply,
    onOpenSheet,
}: ConversationTimelineProps) {
    const { translate, locale } = useI18n();
    const replyTargetFor = useCallback(
        (message: Message): ReplyTarget => {
            const side = messageSide(message);
            const fallback =
                side === "in" ? names.client : side === "agent" ? names.agent : names.actor;
            return targetFromMessage(message, { fallbackAuthorName: fallback });
        },
        [names],
    );

    const data = useMemo<RenderRow[]>(() => {
        const rows = buildTimelineRows({
            messages,
            unreadMarker,
            unread,
            viewerId,
            locale,
            translate,
        });
        const all: RenderRow[] = [...rows];
        if (streaming !== null) {
            all.push({ kind: "streaming", key: "streaming" });
        }
        for (const item of optimistic) {
            all.push({ kind: "optimistic", key: `optimistic-${item.id}`, item });
        }
        return all.reverse();
    }, [messages, unreadMarker, unread, viewerId, locale, translate, streaming, optimistic]);

    const listRef = useRef<FlatList<RenderRow>>(null);
    const atNewest = useRef(true);
    const previousCount = useRef(messages.length);
    const previousConversation = useRef(conversationId);
    const indexOfMessage = useCallback(
        (messageId: string) =>
            data.findIndex(
                (row) =>
                    (row.kind === "message" || row.kind === "system") &&
                    row.message.id === messageId,
            ),
        [data],
    );
    const onJumpStart = useCallback(() => {
        atNewest.current = false;
    }, []);
    const jump = useMessageJump({
        listRef,
        indexOfMessage,
        onJumpStart,
    });
    const cancelJump = jump.cancelJump;

    useEffect(() => {
        if (previousConversation.current !== conversationId) {
            previousConversation.current = conversationId;
            previousCount.current = messages.length;
            atNewest.current = true;
            cancelJump();
            return;
        }
        const previous = previousCount.current;
        previousCount.current = messages.length;
        if (messages.length <= previous || previous === 0) return;
        if (!atNewest.current) return;
        listRef.current?.scrollToOffset({ offset: 0, animated: false });
    }, [messages.length, conversationId, cancelJump]);

    if (loading && messages.length === 0) {
        return (
            <View
                testID="conversation-loading"
                accessible
                accessibilityLabel={translate("conversation.loadingHistory")}
                accessibilityState={{ busy: true }}
                style={{
                    flex: 1,
                    gap: spacing.lg,
                    paddingHorizontal: spacing.xl,
                    paddingVertical: spacing.xl,
                }}
            >
                {[0, 1, 2, 3].map((row) => (
                    <View
                        key={row}
                        style={{ alignItems: row % 2 === 0 ? "flex-start" : "flex-end" }}
                    >
                        <Skeleton width="72%" height={row % 2 === 0 ? 54 : 42} radius="card" />
                    </View>
                ))}
            </View>
        );
    }

    if (error !== null && messages.length === 0) {
        return (
            <View testID="conversation-history-error" style={{ flex: 1 }}>
                <EmptyState
                    tone="error"
                    title={translate("conversation.historyError")}
                    action={
                        <Button
                            testID="conversation-history-retry"
                            variant="secondary"
                            size="sm"
                            onPress={onRetry}
                        >
                            {translate("inbox.retry")}
                        </Button>
                    }
                />
            </View>
        );
    }

    if (messages.length === 0 && streaming === null && optimistic.length === 0) {
        return (
            <View
                testID="conversation-history-empty"
                style={{
                    flex: 1,
                    alignItems: "center",
                    justifyContent: "center",
                    padding: spacing.xxl,
                }}
            >
                <AppText variant="bodyMd" tone="muted" align="center">
                    {translate("conversation.historyEmpty")}
                </AppText>
            </View>
        );
    }

    return (
        <View style={{ flex: 1 }}>
            <FlatList<RenderRow>
                ref={listRef}
                testID="conversation-timeline"
                accessibilityLabel={translate("conversation.historyLabel")}
                data={data}
                inverted
                keyExtractor={(item) => item.key}
                removeClippedSubviews={false}
                keyboardShouldPersistTaps="handled"
                showsVerticalScrollIndicator={false}
                style={{ flex: 1 }}
                scrollEventThrottle={16}
                onScroll={(event) => {
                    const offset = event.nativeEvent?.contentOffset?.y;
                    if (typeof offset === "number") atNewest.current = offset <= 12;
                }}
                onScrollBeginDrag={jump.handleScrollBeginDrag}
                onScrollToIndexFailed={jump.handleScrollToIndexFailed}
                contentContainerStyle={{
                    paddingHorizontal: spacing.xl,
                    paddingVertical: spacing.xl,
                    gap: spacing.lg,
                }}
                renderItem={({ item }) => {
                    if (item.kind === "day") {
                        return <DaySeparator dayKey={item.key} label={item.label} />;
                    }
                    if (item.kind === "unread") {
                        return <UnreadDivider count={item.count} />;
                    }
                    if (item.kind === "system") {
                        return <SystemEventRow message={item.message} locale={locale} />;
                    }
                    if (item.kind === "optimistic") {
                        return (
                            <OptimisticRow
                                item={item.item}
                                onRetry={onRetryOptimistic}
                                currentMemberId={viewerId}
                                isOwnerPersonalLine={isOwnerPersonalLine}
                            />
                        );
                    }
                    if (item.kind === "streaming") {
                        return streaming === null ? null : (
                            <StreamingMessageRow
                                orgId={orgId}
                                agentName={streaming.agentName}
                                tools={streaming.tools}
                                agentId={agentAvatar?.agentId}
                                agentAvatarVersion={agentAvatar?.avatarVersion}
                                agentAvatarBorderColor={agentAvatar?.borderColor}
                                locale={locale}
                            />
                        );
                    }
                    return (
                        <ConversationMessageItem
                            message={item.message}
                            orgId={orgId}
                            conversationId={conversationId}
                            clientName={names.client}
                            agentName={names.agent}
                            actorName={names.actor}
                            channel={channel}
                            avatarVersions={avatarVersions}
                            agentId={agentAvatar?.agentId}
                            agentAvatarVersion={agentAvatar?.avatarVersion}
                            agentAvatarBorderColor={agentAvatar?.borderColor ?? null}
                            locale={locale}
                            currentMemberId={viewerId}
                            isOwnerPersonalLine={isOwnerPersonalLine}
                            onReply={
                                onReply === undefined
                                    ? undefined
                                    : (message) => onReply(replyTargetFor(message))
                            }
                            onOpenSheet={onOpenSheet}
                            onQuotePress={(reply) => jump.jumpToReply(reply)}
                            highlighted={jump.highlightedMessageId === item.message.id}
                            highlightOpacity={jump.highlightOpacity}
                        />
                    );
                }}
                ListFooterComponent={
                    hasMore ? (
                        <View style={{ alignItems: "center", paddingVertical: spacing.lg }}>
                            <Button
                                testID="conversation-load-more"
                                variant="subtle"
                                size="sm"
                                loading={loadingMore}
                                onPress={onLoadMore}
                            >
                                {translate("conversation.loadMoreMessages")}
                            </Button>
                        </View>
                    ) : undefined
                }
            />
            {jump.notice === null ? null : (
                <View
                    pointerEvents="box-none"
                    style={{
                        position: "absolute",
                        left: spacing.xl,
                        right: spacing.xl,
                        bottom: spacing.lg,
                        alignItems: "center",
                    }}
                >
                    <Toast
                        testID="conversation-reply-notice"
                        tone="warn"
                        title={translate(noticeTextKey(jump.notice.state))}
                        duration={4800}
                        onDismiss={jump.dismissNotice}
                        dismissLabel={translate("bot.trayDismiss")}
                    />
                </View>
            )}
        </View>
    );
}
