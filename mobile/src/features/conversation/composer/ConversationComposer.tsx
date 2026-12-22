import { View } from "react-native";
import { useI18n } from "../../../i18n";
import { spacing, useTheme } from "../../../theme";
import { AppText, Button, Surface } from "../../../ui";
import { MessageBar, type MessageBarNotice } from "../../messaging";
import {
    characterCount,
    composerCanSend,
    composerHint,
    composerPlaceholderKey,
    composerShowCounter,
    composerTooLong,
    composerWhatsappWarning,
    LIMIT_SEND_BYTES,
    sendLabelKey,
} from "./composerState";

export type ConversationComposerProps = {
    draft: string;
    onDraftChange: (value: string) => void;
    canReply: boolean;
    closed: boolean;
    reopenOnSend: boolean;
    aiActive: boolean;
    actorName: string;
    sending: boolean;
    error: string | null;
    conflict: boolean;
    onReload: () => void;
    channel: string | null;
    onSend: (text: string) => void;
    reopened: boolean;
    testID?: string;
};

export function ConversationComposer({
    draft,
    onDraftChange,
    canReply,
    closed,
    reopenOnSend,
    aiActive,
    actorName,
    sending,
    error,
    conflict,
    onReload,
    channel,
    onSend,
    reopened,
    testID = "conversation-composer",
}: ConversationComposerProps) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const flags = { canReply, closed, reopenOnSend, sending };
    const canSend = composerCanSend(flags, draft);
    const sendAvailable = composerCanSend({ ...flags, sending: false }, draft);
    const tooLong = composerTooLong(draft);
    const characters = characterCount(draft);
    const whatsappWarning = composerWhatsappWarning(channel, draft);
    const hint = composerHint({ canReply, closed, reopenOnSend, aiActive, actorName });
    const resolvedHint = translate(hint.key, hint.params);
    const placeholder = translate(composerPlaceholderKey({ closed, reopenOnSend }));
    const sendLabel = translate(sendLabelKey({ reopenOnSend, aiActive }));
    const readOnly = !canReply || (closed && !reopenOnSend);
    const composerLabel = translate("conversation.composerLabel");

    const notices: MessageBarNotice[] = [];
    if (composerShowCounter(draft)) {
        notices.push({
            key: "counter",
            testID: "conversation-composer-counter",
            tone: "muted",
            text: translate("conversation.composerCharacterCount", {
                count: characters,
                limit: LIMIT_SEND_BYTES,
            }),
        });
    }
    if (whatsappWarning) {
        notices.push({
            key: "whatsapp-warning",
            testID: "conversation-composer-whatsapp-warning",
            tone: "warning",
            text: translate("conversation.composerWhatsappWarning"),
        });
    }
    if (tooLong) {
        notices.push({
            key: "too-long",
            testID: "conversation-composer-too-long",
            tone: "danger",
            text: translate("conversation.composerTooLong"),
        });
    }
    if (reopened) {
        notices.push({
            key: "reopened",
            testID: "conversation-composer-reopened",
            tone: "success",
            text: translate("conversation.reopenedAnnouncement"),
        });
    }

    return (
        <View
            testID={`${testID}-form`}
            style={{ backgroundColor: tokens.popSurfacePanel }}
        >
            {conflict ? (
                <Surface
                    testID="conversation-composer-conflict"
                    tone="warn"
                    rounded="button"
                    padding="md"
                    style={{ gap: spacing.xs, marginHorizontal: spacing.md, marginTop: spacing.sm }}
                >
                    <View role="alert" accessibilityLiveRegion="assertive">
                        <AppText variant="bodySm" tone="warning">
                            {translate("conversation.conflictReloading")}
                        </AppText>
                    </View>
                    <AppText variant="bodySm" tone="secondary">
                        {translate("conversation.conflictDraftPreserved")}
                    </AppText>
                    <Button
                        testID="conversation-composer-reload"
                        variant="subtle"
                        size="sm"
                        onPress={onReload}
                    >
                        {translate("conversation.conflictReload")}
                    </Button>
                </Surface>
            ) : null}
            <MessageBar
                testID={testID}
                inputTestID={`${testID}-input`}
                sendTestID={`${testID}-send`}
                value={draft}
                onChangeText={onDraftChange}
                onSend={() => {
                    if (!canSend) return;
                    onSend(draft.trim());
                }}
                sendLabel={sendLabel}
                contextLine={resolvedHint}
                notices={notices}
                error={error}
                placeholder={placeholder}
                label={composerLabel}
                sending={sending}
                canSend={sendAvailable}
                readOnly={readOnly}
                readOnlyNotice={resolvedHint}
            />
        </View>
    );
}
