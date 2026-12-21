import { useCallback, useEffect, useState } from "react";
import { useRouter } from "expo-router";
import { lastThreadByOrg } from "@console/components/assistant/threadMemory";
import { useI18n } from "../../../i18n";
import { AppText, EmptyState, Screen } from "../../../ui";
import { BotComposer } from "../composer/BotComposer";
import { botHistoryPath, botInboxPath } from "../history/botPaths";
import { useNewThread } from "../history/useNewThread";
import { BotHeader } from "./BotHeader";
import { BotMessageList } from "./BotMessageList";
import { useBotTurn } from "./useBotTurn";
import { BotTray } from "../tray/BotTray";

export type BotThreadScreenProps = {
    orgId: string;
    threadId: string;
};

export function BotThreadScreen({ orgId, threadId }: BotThreadScreenProps) {
    const { translate } = useI18n();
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

    if (disabled) {
        return (
            <Screen testID="bot-thread-screen" scroll={false} header={<BotHeader onBack={back} />}>
                <EmptyState
                    testID="bot-thread-disabled"
                    title={translate("assistant.disabledTitle")}
                    description={translate("assistant.disabledDescription")}
                />
            </Screen>
        );
    }

    const shownError = error ?? newError;

    return (
        <Screen
            testID="bot-thread-screen"
            scroll={false}
            header={
                <BotHeader
                    onBack={back}
                    onNew={startNew}
                    newBusy={creating}
                    newTestID="bot-thread-new"
                />
            }
            footer={
                <BotComposer
                    value={draft}
                    streaming={streaming}
                    disabled={creating}
                    onChangeText={setDraft}
                    onSend={handleSend}
                    onStop={() => {
                        void stop();
                    }}
                />
            }
        >
            <BotTray orgId={orgId} threadId={threadId} />
            <BotMessageList messages={messages} onOpenConversation={handleOpenConversation} />
            {shownError === null ? null : (
                <AppText testID="bot-thread-error" role="alert" tone="danger" variant="bodySm">
                    {shownError}
                </AppText>
            )}
        </Screen>
    );
}
