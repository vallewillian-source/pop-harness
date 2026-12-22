import { useCallback, useState } from "react";
import { ActivityIndicator, Pressable, View } from "react-native";
import { useRouter } from "expo-router";
import { createThread } from "@console/api/assistant";
import { lastThreadByOrg } from "@console/components/assistant/threadMemory";
import type { InboxConversation } from "@console/api/inbox";
import { useI18n } from "../../../i18n";
import { IconBot } from "../../../icons";
import { useSession } from "../../../session";
import { radii, spacing, useTheme } from "../../../theme";
import { AppText, IconButton, Toast } from "../../../ui";
import {
    conversationBotContext,
    setPendingBotContext,
} from "../../bot/context/botContext";

export type AskBotButtonProps = {
    orgId: string;
    conversation: InboxConversation;
    variant?: "icon" | "row";
};

export function AskBotButton({ orgId, conversation, variant = "icon" }: AskBotButtonProps) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const router = useRouter();
    const { level } = useSession();
    const [busy, setBusy] = useState(false);
    const [failed, setFailed] = useState(false);

    const ask = useCallback(async () => {
        if (busy) return;
        setBusy(true);
        setFailed(false);
        try {
            const thread = await createThread(orgId);
            setPendingBotContext(
                thread.id,
                conversationBotContext(conversation.id, level),
            );
            lastThreadByOrg.set(orgId, thread.id);
            router.push(
                `/orgs/${encodeURIComponent(orgId)}/bot/${encodeURIComponent(thread.id)}`,
            );
        } catch {
            setFailed(true);
        } finally {
            setBusy(false);
        }
    }, [busy, conversation.id, level, orgId, router]);

    const label = translate("bot.askPopBot", { bot: translate("assistant.headerTitle") });

    return (
        <View style={{ position: "relative" }}>
            {variant === "row" ? (
                <Pressable
                    testID="conversation-ask-bot"
                    accessibilityRole="button"
                    accessibilityLabel={label}
                    accessibilityState={{ disabled: busy, busy }}
                    disabled={busy}
                    onPress={() => {
                        void ask();
                    }}
                    style={({ pressed }) => ({
                        minHeight: 44,
                        flexDirection: "row",
                        alignItems: "center",
                        gap: spacing.md,
                        paddingHorizontal: spacing.lg,
                        paddingVertical: spacing.sm,
                        borderRadius: radii.item,
                        backgroundColor: pressed && !busy ? tokens.popSurfaceHover : "transparent",
                        opacity: busy ? 0.6 : 1,
                    })}
                >
                    <IconBot size={18} color={tokens.popTextSecondary} />
                    <AppText
                        variant="labelMd"
                        tone="primary"
                        numberOfLines={1}
                        style={{ flex: 1, minWidth: 0 }}
                    >
                        {label}
                    </AppText>
                    {busy ? (
                        <ActivityIndicator
                            testID="conversation-ask-bot-spinner"
                            size="small"
                            color={tokens.pophAccentInk}
                        />
                    ) : null}
                </Pressable>
            ) : (
                <IconButton
                    testID="conversation-ask-bot"
                    label={label}
                    variant="subtle"
                    loading={busy}
                    disabled={busy}
                    onPress={() => {
                        void ask();
                    }}
                >
                    <IconBot size={18} />
                </IconButton>
            )}
            {failed ? (
                <View
                    style={{
                        position: "absolute",
                        top: variant === "row" ? 48 : 44,
                        right: 0,
                        width: 260,
                        zIndex: 20,
                    }}
                >
                    <Toast
                        testID="conversation-ask-bot-error"
                        tone="danger"
                        title={translate("assistant.error")}
                        onDismiss={() => setFailed(false)}
                        dismissLabel={translate("bot.trayDismiss")}
                    />
                </View>
            ) : null}
        </View>
    );
}
