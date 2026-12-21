import { useEffect, useRef } from "react";
import { ScrollView, View, type ScrollViewInstance } from "react-native";
import { formatTime } from "@console/i18n/format";
import { useI18n } from "../../../i18n";
import { BotMarkdown } from "../../../markdown/BotMarkdown";
import { radii, spacing, useTheme } from "../../../theme";
import { AppText } from "../../../ui";
import { BotResourceList } from "../resources/BotResourceList";
import { BotAvatar } from "./BotAvatar";
import type { BotChatMessage } from "./threadMessages";

function TypingDots() {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    return (
        <View
            testID="bot-typing"
            accessibilityLabel={translate("assistant.headerTitle")}
            style={{ flexDirection: "row", alignItems: "center", gap: spacing.xs }}
        >
            {[0, 1, 2].map((index) => (
                <View
                    key={index}
                    style={{
                        width: 6,
                        height: 6,
                        borderRadius: 3,
                        backgroundColor: tokens.popTextMuted,
                        opacity: index === 1 ? 0.7 : index === 2 ? 0.4 : 1,
                    }}
                />
            ))}
        </View>
    );
}

export type BotMessageListProps = {
    messages: BotChatMessage[];
    onOpenConversation: (conversationId: string) => void;
};

export function BotMessageList({ messages, onOpenConversation }: BotMessageListProps) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const scroller = useRef<ScrollViewInstance | null>(null);
    const scrollToEnd = () => {
        scroller.current?.scrollToEnd({ animated: false });
    };

    useEffect(() => {
        scrollToEnd();
    }, [messages]);

    const visible = messages.filter(
        (message) =>
            message.role !== "assistant" ||
            message.text !== "" ||
            message.pending === true ||
            (message.resources !== undefined && message.resources.length > 0),
    );

    return (
        <ScrollView
            ref={scroller}
            testID="bot-messages"
            style={{ flex: 1 }}
            contentContainerStyle={{ gap: spacing.lg, paddingVertical: spacing.lg }}
            showsVerticalScrollIndicator={false}
            keyboardShouldPersistTaps="handled"
            onContentSizeChange={scrollToEnd}
        >
            {visible.length === 0 ? (
                <View style={{ alignItems: "center", gap: spacing.sm, paddingVertical: spacing.xxl }}>
                    <BotAvatar size={48} testID="bot-empty-avatar" />
                    <AppText variant="titleMd" tone="primary" align="center">
                        {translate("assistant.emptyTitle")}
                    </AppText>
                    <AppText variant="bodyMd" tone="secondary" align="center">
                        {translate("assistant.emptyDescription")}
                    </AppText>
                </View>
            ) : (
                visible.map((message) => {
                    if (message.role === "system") {
                        return (
                            <AppText
                                key={message.id}
                                testID="bot-message-system"
                                variant="bodySm"
                                tone="muted"
                                align="center"
                            >
                                {message.text}
                            </AppText>
                        );
                    }
                    if (message.role === "user") {
                        return (
                            <View
                                key={message.id}
                                testID="bot-message-user"
                                style={{ alignItems: "flex-end", gap: spacing.xs }}
                            >
                                <View
                                    style={{
                                        maxWidth: "86%",
                                        paddingHorizontal: spacing.lg,
                                        paddingVertical: spacing.md,
                                        borderRadius: radii.card,
                                        borderWidth: 1,
                                        borderColor: tokens.popLine,
                                        backgroundColor: tokens.popSurfaceRaised,
                                    }}
                                >
                                    <AppText variant="bodyMd" tone="primary">
                                        {message.text}
                                    </AppText>
                                </View>
                                <AppText variant="bodySm" tone="muted">
                                    {translate("assistant.you")} · {formatTime(message.createdAt)}
                                </AppText>
                            </View>
                        );
                    }
                    return (
                        <View
                            key={message.id}
                            testID="bot-message-assistant"
                            style={{ flexDirection: "row", alignItems: "flex-start", gap: spacing.md }}
                        >
                            <BotAvatar size={28} />
                            <View style={{ flex: 1, minWidth: 0, gap: spacing.sm }}>
                                <View
                                    style={{
                                        flexDirection: "row",
                                        alignItems: "center",
                                        gap: spacing.sm,
                                    }}
                                >
                                    <AppText variant="labelMd" tone="primary">
                                        {translate("assistant.headerTitle")}
                                    </AppText>
                                    <AppText variant="bodySm" tone="muted">
                                        {formatTime(message.createdAt)}
                                    </AppText>
                                </View>
                                {message.text !== "" ? (
                                    <View testID="bot-answer">
                                        <BotMarkdown text={message.text} />
                                    </View>
                                ) : null}
                                {message.pending === true && message.text === "" ? (
                                    <TypingDots />
                                ) : null}
                                {message.resources !== undefined && message.resources.length > 0 ? (
                                    <BotResourceList
                                        resources={message.resources}
                                        onOpenConversation={onOpenConversation}
                                    />
                                ) : null}
                            </View>
                        </View>
                    );
                })
            )}
        </ScrollView>
    );
}
