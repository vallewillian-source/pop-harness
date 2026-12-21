import { useCallback, useState } from "react";
import { View } from "react-native";
import { useRouter } from "expo-router";
import { createThread } from "@console/api/assistant";
import { lastThreadByOrg } from "@console/components/assistant/threadMemory";
import type { InboxConversation } from "@console/api/inbox";
import { useI18n } from "../../../i18n";
import { IconBot } from "../../../icons";
import { useSession } from "../../../session";
import { IconButton, Toast } from "../../../ui";
import {
    conversationBotContext,
    setPendingBotContext,
} from "../../bot/context/botContext";

export type AskBotButtonProps = {
    orgId: string;
    conversation: InboxConversation;
};

export function AskBotButton({ orgId, conversation }: AskBotButtonProps) {
    const { translate } = useI18n();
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

    return (
        <View style={{ position: "relative" }}>
            <IconButton
                testID="conversation-ask-bot"
                label={translate("bot.askPopBot", { bot: translate("assistant.headerTitle") })}
                variant="subtle"
                loading={busy}
                disabled={busy}
                onPress={() => {
                    void ask();
                }}
            >
                <IconBot size={18} />
            </IconButton>
            {failed ? (
                <View
                    style={{
                        position: "absolute",
                        top: 44,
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
