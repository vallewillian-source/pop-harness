import { useCallback, useRef } from "react";
import { View } from "react-native";
import { ConversationFileError, resolveMaxFileBytes } from "@console/api/conversationFiles";
import type { ReplyTarget } from "@console/replies/types";
import { useUiConfig } from "../../../core/uiConfig";
import { useI18n } from "../../../i18n";
import { spacing, useTheme } from "../../../theme";
import { AppText, Button, Surface } from "../../../ui";
import { MessageBar, type MessageBarNotice } from "../../messaging";
import {
    AttachmentTray,
    useAttachmentQueue,
    type AttachmentUploadHandler,
} from "../../messaging/AttachmentTray";
import { uploadConversationAttachment } from "../../messaging/attachmentUpload";
import { ReplyBanner } from "../reply/ReplyBanner";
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
    orgId?: string;
    conversationId?: string;
    onUploadFile?: AttachmentUploadHandler;
    replyTarget?: ReplyTarget | null;
    replyFocusRequest?: number;
    onCancelReply?: () => void;
    onReplyConsumed?: (replyToMessageId: string) => void;
    currentMemberId?: string | null;
    isOwnerPersonalLine?: boolean;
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
    orgId,
    conversationId,
    onUploadFile,
    replyTarget = null,
    replyFocusRequest,
    onCancelReply,
    onReplyConsumed,
    currentMemberId = null,
    isOwnerPersonalLine = false,
    testID = "conversation-composer",
}: ConversationComposerProps) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const uiConfig = useUiConfig();
    const maxFileBytes = resolveMaxFileBytes(uiConfig.max_file_bytes);
    const flags = { canReply, closed, reopenOnSend, sending };
    const tooLong = composerTooLong(draft);
    const characters = characterCount(draft);
    const whatsappWarning = composerWhatsappWarning(channel, draft);
    const hint = composerHint({ canReply, closed, reopenOnSend, aiActive, actorName });
    const placeholder = translate(composerPlaceholderKey({ closed, reopenOnSend }));
    const sendLabel = translate(sendLabelKey({ reopenOnSend, aiActive }));
    const readOnly = !canReply || (closed && !reopenOnSend);
    const composerLabel = translate("conversation.composerLabel");
    const draftRef = useRef(draft);
    draftRef.current = draft;
    const filesEnabled = channel === "whatsapp";
    const upload = useCallback<AttachmentUploadHandler>(
        (request) => {
            if (onUploadFile !== undefined) return onUploadFile(request);
            if ((orgId ?? "") === "" || (conversationId ?? "") === "") {
                return Promise.reject(
                    new ConversationFileError(0, "invalid", "file upload is unavailable"),
                );
            }
            return uploadConversationAttachment({
                orgId: orgId ?? "",
                conversationId: conversationId ?? "",
                file: request.file,
                clientMessageId: request.clientMessageId,
                caption: request.caption,
                replyToMessageId: request.replyToMessageId ?? null,
                onProgress: request.onProgress,
                signal: request.signal,
            });
        },
        [conversationId, onUploadFile, orgId],
    );
    const queue = useAttachmentQueue({
        enabled: filesEnabled && !readOnly,
        maxFileBytes,
        resetKey: `${orgId ?? ""}:${conversationId ?? ""}`,
        text: draft,
        replyToMessageId: replyTarget?.message_id ?? null,
        onUpload: upload,
        onSendText: (text) => {
            if (readOnly) return false;
            onSend(text);
            return true;
        },
        onTextConsumed: (sentText) => {
            if (draftRef.current.trim() === sentText.trim()) onDraftChange("");
        },
        onReplyConsumed,
    });
    const queueEmpty = queue.items.length === 0;
    const queueReady = !queueEmpty && queue.hasFiles && !queue.hasRejected;
    const textCanSend = composerCanSend(flags, draft);
    const textSendAvailable = composerCanSend({ ...flags, sending: false }, draft);
    const canSend = queueEmpty
        ? textCanSend
        : queueReady && canReply && (!closed || reopenOnSend) && !sending && !queue.uploading && !tooLong;
    const sendAvailable = queueEmpty
        ? textSendAvailable
        : queueReady && canReply && (!closed || reopenOnSend) && !tooLong;
    const attachLabel = filesEnabled
        ? translate("conversation.attachFile")
        : translate("conversation.attachUnavailable");
    const resolvedHint =
        queueReady && canReply && (!closed || reopenOnSend)
            ? translate("conversation.files.captionHint")
            : translate(hint.key, hint.params);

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
            {!readOnly && replyTarget !== null ? (
                <View style={{ paddingHorizontal: spacing.md, paddingTop: spacing.sm }}>
                    <ReplyBanner
                        testID={`${testID}-reply-banner`}
                        reply={replyTarget}
                        currentMemberId={currentMemberId}
                        isOwnerPersonalLine={isOwnerPersonalLine}
                        onCancel={() => onCancelReply?.()}
                    />
                </View>
            ) : null}
            <AttachmentTray
                testID={`${testID}-tray`}
                items={queue.items}
                maxFileBytes={maxFileBytes}
                notice={queue.notice}
                onRemove={queue.remove}
                onRetry={queue.retry}
            />
            <MessageBar
                testID={testID}
                inputTestID={`${testID}-input`}
                sendTestID={`${testID}-send`}
                value={draft}
                onChangeText={onDraftChange}
                onSend={() => {
                    if (!canSend) return;
                    if (!queueEmpty) {
                        void queue.send();
                        return;
                    }
                    onSend(draft.trim());
                }}
                sendLabel={sendLabel}
                contextLine={resolvedHint}
                notices={notices}
                error={error}
                placeholder={placeholder}
                label={composerLabel}
                sending={sending || queue.uploading}
                canSend={sendAvailable}
                hasAttachments={queueReady}
                onAttach={filesEnabled ? () => void queue.pick() : undefined}
                attachLabel={attachLabel}
                attachDisabled={!filesEnabled}
                attachTestID={`${testID}-attach`}
                readOnly={readOnly}
                readOnlyNotice={resolvedHint}
                focusRequest={
                    replyTarget === null
                        ? null
                        : (replyFocusRequest ?? replyTarget.message_id)
                }
            />
        </View>
    );
}
