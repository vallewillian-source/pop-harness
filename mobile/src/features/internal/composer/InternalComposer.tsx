import { useCallback, useRef } from "react";
import { View } from "react-native";
import { ConversationFileError, resolveMaxFileBytes } from "@console/api/conversationFiles";
import { useUiConfig } from "../../../core/uiConfig";
import { useI18n } from "../../../i18n";
import { useTheme } from "../../../theme";
import { MessageBar } from "../../messaging";
import {
    AttachmentTray,
    useAttachmentQueue,
    type AttachmentUploadHandler,
} from "../../messaging/AttachmentTray";
import { uploadInternalAttachment } from "../../messaging/attachmentUpload";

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
        onUpload: upload,
        onSendText: (text) => {
            if (readOnly) return false;
            onSend(text);
            return true;
        },
        onTextConsumed: (sentText) => {
            if (valueRef.current.trim() === sentText.trim()) onChange("");
        },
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
            />
        </View>
    );
}
