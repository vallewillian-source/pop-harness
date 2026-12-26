import { useCallback, useRef } from "react";
import { View } from "react-native";
import { ConversationFileError, resolveMaxFileBytes } from "@console/api/conversationFiles";
import type { ReplyTarget } from "@console/replies/types";
import { useUiConfig } from "../../../core/uiConfig";
import { useI18n } from "../../../i18n";
import { spacing, useTheme } from "../../../theme";
import { MessageBar } from "../../messaging";
import {
    AttachmentTray,
    useAttachmentQueue,
    type AttachmentUploadHandler,
} from "../../messaging/AttachmentTray";
import { uploadInternalAttachment } from "../../messaging/attachmentUpload";
import { ReplyBanner } from "../../conversation/reply/ReplyBanner";

export type InternalComposerProps = {
    value: string;
    onChange: (value: string) => void;
    onSend: (text: string) => void;
    sending: boolean;
    readOnly: boolean;
    placeholder: string;
    error: string | null;
    orgId?: string;
    conversationId?: string;
    onUploadFile?: AttachmentUploadHandler;
    replyTarget?: ReplyTarget | null;
    replyFocusRequest?: number;
    onCancelReply?: () => void;
    onReplyConsumed?: (messageId: string) => void;
    currentMemberId?: string | null;
};

export function InternalComposer({
    value,
    onChange,
    onSend,
    sending,
    readOnly,
    placeholder,
    error,
    orgId,
    conversationId,
    onUploadFile,
    replyTarget = null,
    replyFocusRequest,
    onCancelReply,
    onReplyConsumed,
    currentMemberId = null,
}: InternalComposerProps) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const uiConfig = useUiConfig();
    const maxFileBytes = resolveMaxFileBytes(uiConfig.max_file_bytes);
    const valueRef = useRef(value);
    valueRef.current = value;
    const fileConversation = (orgId ?? "") !== "" && (conversationId ?? "") !== "";
    const filesEnabled = !readOnly && (fileConversation || onUploadFile !== undefined);
    const upload = useCallback<AttachmentUploadHandler>(
        (request) => {
            if (onUploadFile !== undefined) return onUploadFile(request);
            if (!fileConversation) {
                return Promise.reject(
                    new ConversationFileError(0, "invalid", "file upload is unavailable"),
                );
            }
            return uploadInternalAttachment({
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
        [conversationId, fileConversation, onUploadFile, orgId],
    );
    const queue = useAttachmentQueue({
        enabled: filesEnabled,
        maxFileBytes,
        resetKey: `${orgId ?? ""}:${conversationId ?? ""}`,
        text: value,
        replyToMessageId: replyTarget?.message_id ?? null,
        onUpload: upload,
        onSendText: (text) => {
            if (readOnly) return false;
            onSend(text);
            return true;
        },
        onTextConsumed: (sentText) => {
            if (valueRef.current.trim() === sentText.trim()) onChange("");
        },
        onReplyConsumed,
    });
    const queueEmpty = queue.items.length === 0;
    const queueReady = !queueEmpty && queue.hasFiles && !queue.hasRejected;
    const canSend =
        !readOnly &&
        !sending &&
        !queue.uploading &&
        (queueEmpty ? value.trim() !== "" : queueReady);
    const attachLabel = filesEnabled
        ? translate("internal.attachFile")
        : readOnly
          ? translate("internal.readOnly")
          : translate("conversation.attachUnavailable");
    const submit = () => {
        if (!canSend) return;
        if (!queueEmpty) {
            void queue.send();
            return;
        }
        const clean = value.trim();
        if (clean === "") return;
        onSend(clean);
    };
    return (
        <View style={{ backgroundColor: tokens.popSurfacePanel }}>
            {!readOnly && replyTarget !== null ? (
                <View style={{ paddingHorizontal: spacing.md, paddingTop: spacing.sm }}>
                    <ReplyBanner
                        testID="internal-composer-reply-banner"
                        reply={replyTarget}
                        currentMemberId={currentMemberId}
                        onCancel={() => onCancelReply?.()}
                    />
                </View>
            ) : null}
            <AttachmentTray
                testID="internal-composer-tray"
                items={queue.items}
                maxFileBytes={maxFileBytes}
                notice={queue.notice}
                onRemove={queue.remove}
                onRetry={queue.retry}
            />
            <MessageBar
                testID="internal-composer"
                inputTestID="internal-composer-input"
                sendTestID="internal-send"
                value={value}
                onChangeText={onChange}
                onSend={submit}
                sendLabel={translate("internal.send")}
                placeholder={placeholder}
                label={translate("internal.composerLabel")}
                sending={sending || queue.uploading}
                canSend={canSend}
                hasAttachments={queueReady}
                onAttach={filesEnabled ? () => void queue.pick() : undefined}
                attachLabel={attachLabel}
                attachDisabled={!filesEnabled}
                attachTestID="internal-composer-attach"
                submitOnEnter
                error={error}
                readOnly={readOnly}
                readOnlyNotice={translate("internal.readOnly")}
                focusRequest={
                    replyTarget === null
                        ? null
                        : (replyFocusRequest ?? replyTarget.message_id)
                }
            />
        </View>
    );
}
