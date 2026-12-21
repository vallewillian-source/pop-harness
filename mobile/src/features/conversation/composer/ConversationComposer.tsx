import { View } from "react-native";
import { useI18n } from "../../../i18n";
import { IconRefresh, IconSend } from "../../../icons";
import { radii, spacing, useTheme } from "../../../theme";
import { AppText, Button, Surface, TextField } from "../../../ui";
import {
    characterCount,
    composerCanSend,
    composerHint,
    composerLocked,
    composerPlaceholderKey,
    composerShowCounter,
    composerTooLong,
    composerWhatsappWarning,
    LIMIT_SEND_BYTES,
    sendButtonVisible,
    sendLabelKey,
} from "./composerState";

export type OptimisticMessage = {
    id: string;
    text: string;
    status: "sending" | "failed";
};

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
    optimistic: readonly OptimisticMessage[];
    onSend: (text: string) => void;
    onRetry: (id: string) => void;
    reopened: boolean;
    testID?: string;
};

function OptimisticBubble({
    item,
    onRetry,
}: {
    item: OptimisticMessage;
    onRetry: (id: string) => void;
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
                style={{
                    maxWidth: "86%",
                    paddingVertical: spacing.md,
                    paddingHorizontal: spacing.lg,
                    borderWidth: 1,
                    borderRadius: radii.button,
                    borderColor: failed ? tokens.popDangerLine : tokens.popSuccessLine,
                    backgroundColor: failed ? tokens.popDangerSoft : tokens.popSuccessSoft,
                    gap: spacing.xs,
                    opacity: failed ? 1 : 0.72,
                }}
            >
                <AppText testID={`conversation-composer-optimistic-text-${item.id}`} variant="bodyMd">
                    {item.text}
                </AppText>
                {failed ? (
                    <View style={{ flexDirection: "row", justifyContent: "flex-end" }}>
                        <Button
                            testID={`conversation-composer-retry-${item.id}`}
                            variant="secondary"
                            size="sm"
                            icon={<IconRefresh size={14} />}
                            onPress={() => onRetry(item.id)}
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
    optimistic,
    onSend,
    onRetry,
    reopened,
    testID = "conversation-composer",
}: ConversationComposerProps) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const flags = { canReply, closed, reopenOnSend, sending };
    const locked = composerLocked(flags);
    const canSend = composerCanSend(flags, draft);
    const tooLong = composerTooLong(draft);
    const characters = characterCount(draft);
    const whatsappWarning = composerWhatsappWarning(channel, draft);
    const hint = composerHint({ canReply, closed, reopenOnSend, aiActive, actorName });
    const resolvedHint = translate(hint.key, hint.params);
    const placeholder = translate(composerPlaceholderKey({ closed, reopenOnSend }));
    const sendLabel = translate(sendLabelKey({ reopenOnSend, aiActive }));
    const showSend = sendButtonVisible({ closed, reopenOnSend });
    const composerLabel = translate("conversation.composerLabel");

    const submit = () => {
        if (!canSend) return;
        onSend(draft.trim());
    };

    return (
        <Surface
            testID={`${testID}-form`}
            tone="panel"
            rounded="none"
            style={{
                borderTopWidth: 1,
                borderTopColor: tokens.popLine,
                paddingHorizontal: spacing.xl,
                paddingVertical: spacing.md,
                gap: spacing.sm,
            }}
        >
            {conflict ? (
                <Surface
                    testID="conversation-composer-conflict"
                    tone="warn"
                    rounded="button"
                    padding="md"
                    bordered
                    style={{ gap: spacing.xs }}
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

            {optimistic.length === 0 ? null : (
                <View
                    testID="conversation-composer-optimistic"
                    style={{ gap: spacing.sm }}
                >
                    {optimistic.map((item) => (
                        <OptimisticBubble key={item.id} item={item} onRetry={onRetry} />
                    ))}
                </View>
            )}

            <TextField
                testID={testID}
                inputTestID={`${testID}-input`}
                label={composerLabel}
                accessibilityLabel={composerLabel}
                value={draft}
                onChangeText={onDraftChange}
                placeholder={placeholder}
                hint={resolvedHint}
                disabled={locked}
                multiline
                numberOfLines={3}
                returnKeyType="send"
                onSubmitEditing={submit}
            />

            <View
                style={{
                    flexDirection: "row",
                    alignItems: "center",
                    justifyContent: "space-between",
                    gap: spacing.md,
                }}
            >
                <View style={{ flex: 1, minWidth: 0, gap: spacing.micro }}>
                    {composerShowCounter(draft) ? (
                        <AppText
                            testID="conversation-composer-counter"
                            variant="bodySm"
                            tone="muted"
                            accessibilityLiveRegion="polite"
                        >
                            {translate("conversation.composerCharacterCount", {
                                count: characters,
                                limit: LIMIT_SEND_BYTES,
                            })}
                        </AppText>
                    ) : null}
                    {whatsappWarning ? (
                        <AppText
                            testID="conversation-composer-whatsapp-warning"
                            variant="bodySm"
                            tone="warning"
                        >
                            {translate("conversation.composerWhatsappWarning")}
                        </AppText>
                    ) : null}
                </View>
                {showSend ? (
                    <Button
                        testID="conversation-composer-send"
                        variant="primary"
                        size="md"
                        icon={<IconSend size={14} />}
                        loading={sending}
                        disabled={!canSend}
                        accessibilityLabel={sendLabel}
                        onPress={submit}
                    >
                        {sendLabel}
                    </Button>
                ) : null}
            </View>

            {tooLong ? (
                <View role="alert" accessibilityLiveRegion="assertive">
                    <AppText
                        testID="conversation-composer-too-long"
                        variant="bodySm"
                        tone="danger"
                    >
                        {translate("conversation.composerTooLong")}
                    </AppText>
                </View>
            ) : null}

            {error === null ? null : (
                <View role="alert" accessibilityLiveRegion="assertive">
                    <AppText
                        testID="conversation-composer-error"
                        variant="bodySm"
                        tone="danger"
                    >
                        {error}
                    </AppText>
                </View>
            )}

            {reopened ? (
                <AppText
                    testID="conversation-composer-reopened"
                    variant="bodySm"
                    tone="success"
                    role="status"
                    accessibilityLiveRegion="polite"
                >
                    {translate("conversation.reopenedAnnouncement")}
                </AppText>
            ) : null}
        </Surface>
    );
}
