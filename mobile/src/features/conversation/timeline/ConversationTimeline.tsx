import { useMemo } from "react";
import { FlatList, View } from "react-native";
import type { MessageAvatarVersions } from "@console/api/avatars";
import type { ConversationMessage as Message } from "@console/api/conversation";
import { useI18n } from "../../../i18n";
import { spacing, useTheme } from "../../../theme";
import { AppText, Button, EmptyState, Skeleton } from "../../../ui";
import {
    ConversationMessageItem,
    StreamingMessageRow,
    SystemEventRow,
} from "./ConversationMessage";
import {
    buildTimelineRows,
    type TimelineRow,
} from "./timelineRows";

type RenderRow =
    | TimelineRow
    | { kind: "streaming"; key: string };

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
};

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
}: ConversationTimelineProps) {
    const { translate, locale } = useI18n();

    const data = useMemo<RenderRow[]>(() => {
        const rows = buildTimelineRows({
            messages,
            unreadMarker,
            unread,
            viewerId,
            locale,
            translate,
        });
        const all: RenderRow[] =
            streaming === null ? rows : [...rows, { kind: "streaming", key: "streaming" }];
        return [...all].reverse();
    }, [messages, unreadMarker, unread, viewerId, locale, translate, streaming]);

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

    if (messages.length === 0 && streaming === null) {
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
        <FlatList<RenderRow>
            testID="conversation-timeline"
            accessibilityLabel={translate("conversation.historyLabel")}
            data={data}
            inverted
            keyExtractor={(item) => item.key}
            removeClippedSubviews={false}
            keyboardShouldPersistTaps="handled"
            showsVerticalScrollIndicator={false}
            style={{ flex: 1 }}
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
    );
}
