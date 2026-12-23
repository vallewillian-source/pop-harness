import { useId, useRef, type ClipboardEvent, type DragEvent, type KeyboardEvent } from "react";
import {
    IconSend,
    SofaButton,
    SofaIcon,
    SofaIconButton,
    SofaTextarea,
    type SofaIconProps,
} from "@sofacoding/sofa-ui";
import {
    ACCEPTED_FILE_ACCEPT,
    DEFAULT_MAX_FILE_BYTES,
    formatFileLimit,
    uploadInternalConversationFile,
} from "../../api/conversationFiles";
import { useI18n } from "../../i18n";
import { useUiConfig } from "../../ui/UiConfigProvider";
import { AttachmentQueue, useAttachmentQueue, type AttachmentUploadHandler } from "../inbox/AttachmentQueue";

function IconPaperclip(props: SofaIconProps) {
    return (
        <SofaIcon {...props}>
            <path d="m21.44 11.05-9.19 9.19a6 6 0 0 1-8.49-8.49l8.57-8.57A4 4 0 1 1 18 8.84l-8.59 8.57a2 2 0 0 1-2.83-2.83l8.49-8.48" />
        </SofaIcon>
    );
}

export type InternalComposerProps = {
    value: string;
    sending: boolean;
    readOnly: boolean;
    placeholder: string;
    error: string | null;
    onChange: (value: string) => void;
    onSend: () => void;
    orgId?: string;
    conversationId?: string;
    onUploadFile?: AttachmentUploadHandler;
};

export function InternalComposer({
    value,
    sending,
    readOnly,
    placeholder,
    error,
    onChange,
    onSend,
    orgId,
    conversationId,
    onUploadFile,
}: InternalComposerProps) {
    const { translate: t } = useI18n();
    const uiConfig = useUiConfig();
    const maxFileBytes =
        Number.isFinite(uiConfig.max_file_bytes) && uiConfig.max_file_bytes > 0
            ? uiConfig.max_file_bytes
            : DEFAULT_MAX_FILE_BYTES;
    const hintId = useId();
    const pickerHintId = useId();
    const fileInput = useRef<HTMLInputElement | null>(null);
    const valueRef = useRef(value);
    valueRef.current = value;
    const fileConversation = orgId !== undefined && orgId !== "" && conversationId !== undefined && conversationId !== "";
    const filesEnabled = fileConversation;
    const attachEnabled = filesEnabled && !readOnly;
    const attachReason = readOnly ? t("internal.readOnly") : t("conversation.attachUnavailable");
    const attachLabel = attachEnabled ? t("internal.attachFile") : attachReason;
    const pickerHint = t("conversation.files.pickerHint", {
        limit: formatFileLimit(maxFileBytes),
    });
    const upload: AttachmentUploadHandler = (request) => {
        if (onUploadFile !== undefined) return onUploadFile(request);
        if (!fileConversation) return Promise.reject(new Error("file upload is unavailable"));
        return uploadInternalConversationFile({
            orgId: orgId ?? "",
            conversationId: conversationId ?? "",
            file: request.file,
            clientMessageId: request.clientMessageId,
            caption: request.caption,
            onProgress: request.onProgress,
            signal: request.signal,
        });
    };
    const queue = useAttachmentQueue({
        enabled: filesEnabled,
        maxFileBytes,
        resetKey: `${orgId ?? ""}:${conversationId ?? ""}`,
        text: value,
        onUpload: upload,
        onSendText: async () => {
            onSend();
            return true;
        },
        onTextConsumed: (sentText) => {
            if (valueRef.current.trim() === sentText.trim()) onChange("");
        },
    });
    const empty = value.trim() === "";
    const queueEmpty = queue.items.length === 0;
    const canSend =
        !readOnly &&
        !sending &&
        !queue.uploading &&
        (queueEmpty ? !empty : queue.hasFiles && !queue.hasRejected);
    const hint = readOnly
        ? t("internal.readOnly")
        : !queueEmpty && queue.hasFiles && !queue.hasRejected
          ? t("conversation.files.captionHint")
          : t("internal.composerHint");

    const submit = () => {
        if (!canSend) return;
        if (!queueEmpty) {
            void queue.send();
            return;
        }
        onSend();
    };

    const enrollFiles = (files: FileList | File[] | null) => {
        if (!attachEnabled || files === null || files.length === 0) return;
        queue.addFiles(Array.from(files));
    };

    const dragOver = (event: DragEvent<HTMLFormElement>) => {
        if (event.dataTransfer.types.includes("Files")) event.preventDefault();
    };

    const dropped = (event: DragEvent<HTMLFormElement>) => {
        if (event.dataTransfer.files.length === 0) return;
        event.preventDefault();
        enrollFiles(event.dataTransfer.files);
    };

    const pasted = (event: ClipboardEvent<HTMLFormElement>) => {
        if (event.clipboardData.files.length === 0 || !attachEnabled) return;
        event.preventDefault();
        enrollFiles(event.clipboardData.files);
    };

    const keyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
        if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
            event.preventDefault();
            submit();
        }
    };

    return (
        <form
            className="poph-internal-composer"
            aria-label={t("internal.composerLabel")}
            onSubmit={(event) => {
                event.preventDefault();
                submit();
            }}
            onDragOver={dragOver}
            onDrop={dropped}
            onPaste={pasted}
        >
            <AttachmentQueue
                items={queue.items}
                maxFileBytes={maxFileBytes}
                notice={queue.notice}
                onRemove={queue.remove}
                onRetry={queue.retry}
            />
            <div className="poph-internal-composer__row">
                <SofaIconButton
                    className="poph-internal-composer__attach"
                    label={attachLabel}
                    size={36}
                    disabled={!attachEnabled}
                    aria-disabled={!attachEnabled}
                    aria-describedby={attachEnabled ? pickerHintId : "poph-internal-composer-hint"}
                    title={attachEnabled ? pickerHint : attachReason}
                    onClick={() => fileInput.current?.click()}
                >
                    <IconPaperclip size={15} aria-hidden="true" />
                </SofaIconButton>
                {attachEnabled && (
                    <>
                        <input
                            ref={fileInput}
                            className="poph-visually-hidden"
                            type="file"
                            multiple
                            accept={ACCEPTED_FILE_ACCEPT}
                            tabIndex={-1}
                            aria-hidden="true"
                            onChange={(event) => {
                                const files = Array.from(event.currentTarget.files ?? []);
                                event.currentTarget.value = "";
                                queue.addFiles(files);
                            }}
                        />
                        <span id={pickerHintId} className="poph-visually-hidden">
                            {pickerHint}
                        </span>
                    </>
                )}
                <SofaTextarea
                    className="poph-internal-composer__field"
                    rows={1}
                    resize="none"
                    value={value}
                    disabled={readOnly || sending}
                    aria-label={t("internal.composerLabel")}
                    aria-describedby={hintId}
                    placeholder={placeholder}
                    onChange={(event) => onChange(event.target.value)}
                    onKeyDown={keyDown}
                />
                <SofaButton
                    type="submit"
                    variant="primary"
                    size="md"
                    className="poph-internal-composer__send"
                    icon={<IconSend size={14} aria-hidden="true" />}
                    loading={sending || queue.uploading}
                    disabled={!canSend}
                >
                    {t("internal.send")}
                </SofaButton>
            </div>
            <p className="poph-internal-composer__hint" id={hintId}>
                {hint}
            </p>
            {error !== null && (
                <p className="poph-internal-composer__error" role="alert">
                    {error}
                </p>
            )}
        </form>
    );
}
