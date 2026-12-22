import { useCallback, useContext, useEffect, useState } from "react";
import { View } from "react-native";
import { SafeAreaInsetsContext, type EdgeInsets } from "react-native-safe-area-context";
import { useRouter } from "expo-router";
import { lastThreadByOrg } from "@console/components/assistant/threadMemory";
import { useI18n } from "../../../i18n";
import { spacing, useTheme } from "../../../theme";
import { EmptyState } from "../../../ui";
import { BotComposer } from "../composer/BotComposer";
import { botHistoryPath, botInboxPath } from "../history/botPaths";
import { useNewThread } from "../history/useNewThread";
import { BotHeader } from "./BotHeader";
import { BotMessageList } from "./BotMessageList";
import { useBotTurn } from "./useBotTurn";
import { BotTray } from "../tray/BotTray";

const ZERO_INSETS: EdgeInsets = { top: 0, left: 0, right: 0, bottom: 0 };

export type BotThreadScreenProps = {
    orgId: string;
    threadId: string;
};

export function BotThreadScreen({ orgId, threadId }: BotThreadScreenProps) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const insets = useContext(SafeAreaInsetsContext) ?? ZERO_INSETS;
    const router = useRouter();
    const [draft, setDraft] = useState("");
    const { messages, streaming, error, send, stop, clearError } = useBotTurn(orgId, threadId);
    const {
        start: startNew,
        creating,
        error: newError,
        disabled,
        clearError: clearNewError,
    } = useNewThread(orgId, "replace");

    useEffect(() => {
        lastThreadByOrg.set(orgId, threadId);
    }, [orgId, threadId]);

    const back = useCallback(() => {
        router.push(botHistoryPath(orgId));
    }, [orgId, router]);

    const handleSend = useCallback(
        (text: string) => {
            setDraft("");
            clearError();
            clearNewError();
            void send(text);
        },
        [clearError, clearNewError, send],
    );

    const handleOpenConversation = useCallback(
        (conversationId: string) => {
            router.push(botInboxPath(orgId, conversationId));
        },
        [orgId, router],
    );

    const rootStyle = {
        flex: 1,
        backgroundColor: tokens.popBg,
        paddingBottom: insets.bottom,
    };

    if (disabled) {
        return (
            <View testID="bot-thread-screen" style={rootStyle}>
                <BotHeader onBack={back} />
                <View
                    style={{
                        flex: 1,
                        justifyContent: "center",
                        paddingHorizontal: spacing.xl,
                    }}
                >
                    <EmptyState
                        testID="bot-thread-disabled"
                        title={translate("assistant.disabledTitle")}
                        description={translate("assistant.disabledDescription")}
                    />
                </View>
            </View>
        );
    }

    const shownError = error ?? newError;

    return (
        <View testID="bot-thread-screen" style={rootStyle}>
            <BotHeader
                onBack={back}
                onNew={startNew}
                newBusy={creating}
                newTestID="bot-thread-new"
            />
            <View style={{ flex: 1, paddingHorizontal: spacing.xl, gap: spacing.xl }}>
                <BotTray orgId={orgId} threadId={threadId} />
                <BotMessageList messages={messages} onOpenConversation={handleOpenConversation} />
            </View>
            <BotComposer
                value={draft}
                streaming={streaming}
                disabled={creating}
                error={shownError}
                onChangeText={setDraft}
                onSend={handleSend}
                onStop={() => {
                    void stop();
                }}
            />
        </View>
    );
}
