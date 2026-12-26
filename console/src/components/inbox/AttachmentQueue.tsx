import { useCallback, useEffect, useRef, useState } from "react";
import { IconClose, SofaButton, SofaIcon, SofaIconButton, SofaProgress } from "@sofacoding/sofa-ui";
import {
    CAPTION_MAX_CHARS,
    MAX_FILES_PER_SEND,
    formatFileLimit,
    formatFileSize,
    isAbortError,
    isAcceptedFileType,
} from "../../api/conversationFiles";
import { useI18n } from "../../i18n";
import type { I18n } from "../../i18n/types";
import { newClientMessageId } from "./conversationData";

export type AttachmentQueueReason =
    | { kind: "too_large"; limit: number }
    | { kind: "type_not_accepted" }
    | { kind: "storage_unavailable" }
    | { kind: "upload_failed" }
    | { kind: "queue_full" }
    | { kind: "not_confirmed" }
    | { kind: "reply_target_not_found" };

export type AttachmentQueueStatus = "queued" | "rejected" | "uploading" | "failed";

export type AttachmentQueueItem = {
    id: string;
    file: File;
    name: string;
    size: number;
    clientMessageId: string;
    status: AttachmentQueueStatus;
    progress: number;
    caption: string;
    reason: AttachmentQueueReason | null;
};

export type AttachmentUploadRequest = {
    file: File;
    clientMessageId: string;
    caption: string;
    replyToMessageId?: string;
    onProgress: (percent: number) => void;
    signal: AbortSignal;
};

export type AttachmentUploadHandler = (request: AttachmentUploadRequest) => Promise<unknown>;

export type UseAttachmentQueueOptions = {
    enabled: boolean;
    maxFileBytes: number;
    resetKey?: string;
    text: string;
    replyToMessageId?: string | null;
    onUpload: AttachmentUploadHandler;
    onSendText?: (text: string) => Promise<boolean | "reply_target_not_found">;
    onTextConsumed?: (sentText: string) => void;
    onReplyConsumed?: () => void;
    onReplyTargetGone?: () => void;
};

export type AttachmentQueueState = {
    items: AttachmentQueueItem[];
    uploading: boolean;
    notice: AttachmentQueueReason | null;
    hasRejected: boolean;
    hasFiles: boolean;
    addFiles: (files: File[]) => void;
    remove: (id: string) => void;
    retry: (id: string) => void;
    send: () => Promise<boolean>;
};

let localSequence = 0;

function localId(): string {
    localSequence += 1;
    return `attachment_local_${localSequence}`;
}

function failureReason(error: unknown, fallbackLimit: number): AttachmentQueueReason {
    const record = error as { code?: unknown; details?: { limit_bytes?: unknown } | null } | null;
    const code = typeof record?.code === "string" ? record.code : "";
    if (code === "file_too_large") {
        const limit = record?.details?.limit_bytes;
        return {
            kind: "too_large",
            limit: typeof limit === "number" ? limit : fallbackLimit,
        };
    }
    if (code === "file_type_not_accepted") return { kind: "type_not_accepted" };
    if (code === "storage_unavailable") return { kind: "storage_unavailable" };
    if (code === "send_not_confirmed") return { kind: "not_confirmed" };
    if (code === "reply_target_not_found") return { kind: "reply_target_not_found" };
    return { kind: "upload_failed" };
}

function reasonText(
    reason: AttachmentQueueReason,
    name: string,
    t: I18n["translate"],
): string {
    switch (reason.kind) {
        case "too_large":
            return t("conversation.files.tooLarge", { limit: formatFileLimit(reason.limit) });
        case "type_not_accepted":
            return t("conversation.files.typeNotAccepted");
        case "storage_unavailable":
            return t("conversation.files.storageUnavailable");
        case "upload_failed":
            return t("conversation.files.uploadFailed", { name });
        case "queue_full":
            return t("conversation.files.queueFull");
        case "not_confirmed":
            return t("conversation.media.send.unconfirmed");
        case "reply_target_not_found":
            return t("conversation.reply.targetGone");
    }
}

function IconPaperclip({ size = 13 }: { size?: number }) {
    return (
        <SofaIcon size={size} aria-hidden="true">
            <path d="m21.44 11.05-9.19 9.19a6 6 0 0 1-8.49-8.49l8.57-8.57A4 4 0 1 1 18 8.84l-8.59 8.57a2 2 0 0 1-2.83-2.83l8.49-8.48" />
        </SofaIcon>
    );
}

export function useAttachmentQueue({
    enabled,
    maxFileBytes,
    resetKey = "",
    text,
    replyToMessageId = null,
    onUpload,
    onSendText,
    onTextConsumed,
    onReplyConsumed,
    onReplyTargetGone,
}: UseAttachmentQueueOptions): AttachmentQueueState {
    const [items, setItems] = useState<AttachmentQueueItem[]>([]);
    const [uploading, setUploading] = useState(false);
    const [notice, setNotice] = useState<AttachmentQueueReason | null>(null);
    const itemsRef = useRef<AttachmentQueueItem[]>([]);
    const uploadingRef = useRef(false);
    const controllersRef = useRef(new Map<string, AbortController>());
    const aliveRef = useRef(true);
    const textRef = useRef(text);
    textRef.current = text;
    const maxFileBytesRef = useRef(maxFileBytes);
    maxFileBytesRef.current = maxFileBytes;
    const onUploadRef = useRef(onUpload);
    onUploadRef.current = onUpload;
    const onSendTextRef = useRef(onSendText);
    onSendTextRef.current = onSendText;
    const onTextConsumedRef = useRef(onTextConsumed);
    onTextConsumedRef.current = onTextConsumed;
    const replyToMessageIdRef = useRef(replyToMessageId);
    replyToMessageIdRef.current = replyToMessageId;
    const onReplyConsumedRef = useRef(onReplyConsumed);
    onReplyConsumedRef.current = onReplyConsumed;
    const onReplyTargetGoneRef = useRef(onReplyTargetGone);
    onReplyTargetGoneRef.current = onReplyTargetGone;

    const commitItems = useCallback((next: AttachmentQueueItem[]) => {
        itemsRef.current = next;
        if (aliveRef.current) setItems(next);
    }, []);

    const setUploadingSafe = useCallback((value: boolean) => {
        uploadingRef.current = value;
        if (aliveRef.current) setUploading(value);
    }, []);

    const setNoticeSafe = useCallback((reason: AttachmentQueueReason | null) => {
        if (aliveRef.current) setNotice(reason);
    }, []);

    const abortAll = useCallback(() => {
        for (const controller of controllersRef.current.values()) controller.abort();
        controllersRef.current.clear();
    }, []);

    useEffect(() => {
        aliveRef.current = true;
        return () => {
            aliveRef.current = false;
            abortAll();
        };
    }, [abortAll]);

    useEffect(() => {
        abortAll();
        uploadingRef.current = false;
        itemsRef.current = [];
        setItems([]);
        setUploading(false);
        setNotice(null);
    }, [resetKey, abortAll]);

    const addFiles = useCallback(
        (files: File[]) => {
            if (!enabled || files.length === 0) return;
            let next = [...itemsRef.current];
            let full = false;
            for (const file of files) {
                if (next.length >= MAX_FILES_PER_SEND) {
                    full = true;
                    continue;
                }
                const reason: AttachmentQueueReason | null =
                    file.size > maxFileBytesRef.current
                        ? { kind: "too_large", limit: maxFileBytesRef.current }
                        : !isAcceptedFileType(file)
                          ? { kind: "type_not_accepted" }
                          : null;
                next.push({
                    id: localId(),
                    file,
                    name: file.name,
                    size: file.size,
                    clientMessageId: newClientMessageId(),
                    status: reason === null ? "queued" : "rejected",
                    progress: 0,
                    caption: "",
                    reason,
                });
            }
            commitItems(next);
            setNoticeSafe(full ? { kind: "queue_full" } : null);
        },
        [commitItems, enabled, setNoticeSafe],
    );

    const remove = useCallback(
        (id: string) => {
            const controller = controllersRef.current.get(id);
            if (controller !== undefined) {
                controller.abort();
                controllersRef.current.delete(id);
            }
            commitItems(itemsRef.current.filter((item) => item.id !== id));
            setNoticeSafe(null);
        },
        [commitItems, setNoticeSafe],
    );

    const send = useCallback(async (): Promise<boolean> => {
        if (!enabled || uploadingRef.current) return false;
        const current = itemsRef.current;
        if (current.some((item) => item.status === "rejected")) return false;
        const pending = current.filter(
            (item) => item.status === "queued" || item.status === "failed",
        );
        if (pending.length === 0) return false;
        const rawText = textRef.current.trim();
        const characters = Array.from(rawText).length;
        const captionText =
            characters >= 1 && characters <= CAPTION_MAX_CHARS ? rawText : "";
        const trailingText = characters > CAPTION_MAX_CHARS ? rawText : "";
        const firstId = pending[0]?.id ?? null;
        const replyId = replyToMessageIdRef.current?.trim() || null;
        const prepared = itemsRef.current.map((item) =>
            item.id === firstId && captionText !== ""
                ? { ...item, caption: captionText }
                : item,
        );
        commitItems(prepared);
        setUploadingSafe(true);
        let aborted = false;
        let failed = false;
        for (const itemId of pending.map((item) => item.id)) {
            const item = itemsRef.current.find((candidate) => candidate.id === itemId);
            if (item === undefined || item.status === "rejected") continue;
            const controller = new AbortController();
            controllersRef.current.set(itemId, controller);
            const caption = itemId === firstId ? captionText : item.caption;
            commitItems(
                itemsRef.current.map((candidate) =>
                    candidate.id === itemId
                        ? {
                              ...candidate,
                              status: "uploading",
                              progress: 0,
                              reason: null,
                              caption,
                          }
                        : candidate,
                ),
            );
            try {
                const uploadRequest: AttachmentUploadRequest = {
                    file: item.file,
                    clientMessageId: item.clientMessageId,
                    caption,
                    signal: controller.signal,
                    onProgress: (percent) => {
                        const clamped = Math.min(100, Math.max(0, Math.round(percent)));
                        commitItems(
                            itemsRef.current.map((candidate) =>
                                candidate.id === itemId
                                    ? { ...candidate, progress: clamped }
                                    : candidate,
                            ),
                        );
                    },
                };
                if (itemId === firstId && replyId !== null) {
                    uploadRequest.replyToMessageId = replyId;
                }
                await onUploadRef.current(uploadRequest);
                controllersRef.current.delete(itemId);
                commitItems(itemsRef.current.filter((candidate) => candidate.id !== itemId));
                if (itemId === firstId) {
                    if (replyId !== null) onReplyConsumedRef.current?.();
                    if (captionText !== "") onTextConsumedRef.current?.(captionText);
                }
            } catch (error) {
                controllersRef.current.delete(itemId);
                if (isAbortError(error)) {
                    aborted = true;
                    break;
                }
                const reason = failureReason(error, maxFileBytesRef.current);
                commitItems(
                    itemsRef.current.map((candidate) =>
                        candidate.id === itemId
                            ? { ...candidate, status: "failed", progress: 0, reason }
                            : candidate,
                    ),
                );
                if (reason.kind === "reply_target_not_found") {
                    onReplyTargetGoneRef.current?.();
                }
                failed = true;
                break;
            }
        }
        if (!aborted && !failed && trailingText !== "") {
            const sent = (await onSendTextRef.current?.(trailingText)) ?? false;
            if (sent === true) onTextConsumedRef.current?.(trailingText);
            else failed = true;
        }
        setUploadingSafe(false);
        return !aborted && !failed;
    }, [commitItems, enabled, setUploadingSafe]);

    const retry = useCallback(
        (id: string) => {
            if (uploadingRef.current) return;
            const next = itemsRef.current.map((item) =>
                item.id === id && item.status === "failed"
                    ? { ...item, status: "queued" as const, reason: null, progress: 0 }
                    : item,
            );
            commitItems(next);
            void send();
        },
        [commitItems, send],
    );

    const hasRejected = items.some((item) => item.status === "rejected");
    const hasFiles = items.some((item) => item.status !== "rejected");

    return {
        items,
        uploading,
        notice,
        hasRejected,
        hasFiles,
        addFiles,
        remove,
        retry,
        send,
    };
}

export type AttachmentQueueProps = {
    items: AttachmentQueueItem[];
    maxFileBytes: number;
    notice: AttachmentQueueReason | null;
    onRemove: (id: string) => void;
    onRetry: (id: string) => void;
};

export function AttachmentQueue({
    items,
    maxFileBytes,
    notice,
    onRemove,
    onRetry,
}: AttachmentQueueProps) {
    const { translate: t } = useI18n();
    if (items.length === 0 && notice === null) return null;
    return (
        <div
            className="poph-attach-queue"
            role="group"
            aria-label={t("conversation.files.queueLabel")}
        >
            <div className="poph-attach-queue__head">
                <span className="poph-attach-queue__title">
                    {t("conversation.files.queueLabel")}
                </span>
                <span className="poph-attach-queue__hint">
                    {t("conversation.files.queueHint", {
                        limit: formatFileLimit(maxFileBytes),
                    })}
                </span>
            </div>
            {items.length > 0 && (
                <ul className="poph-attach-queue__list">
                    {items.map((item) => {
                        const uploading = item.status === "uploading";
                        const removeLabel = uploading
                            ? t("conversation.files.cancelUpload", { name: item.name })
                            : t("conversation.removeAttachment", { name: item.name });
                        return (
                            <li
                                key={item.id}
                                className={`poph-attach-chip poph-attach-chip--${item.status}`}
                                data-status={item.status}
                                aria-busy={uploading || undefined}
                            >
                                <div className="poph-attach-chip__row">
                                    <span className="poph-attach-chip__icon" aria-hidden="true">
                                        <IconPaperclip />
                                    </span>
                                    <span
                                        className="poph-attach-chip__name"
                                        title={item.name}
                                    >
                                        {item.name}
                                    </span>
                                    <span className="poph-attach-chip__size">
                                        {formatFileSize(item.size)}
                                    </span>
                                    {uploading && (
                                        <span className="poph-attach-chip__progress">
                                            <SofaProgress
                                                value={item.progress}
                                                max={100}
                                                height={2}
                                                label={t("conversation.files.uploading", {
                                                    name: item.name,
                                                    percent: item.progress,
                                                })}
                                            />
                                            <span className="poph-attach-chip__percent">
                                                {item.progress}%
                                            </span>
                                        </span>
                                    )}
                                    {item.status === "failed" && (
                                        <SofaButton
                                            variant="subtle"
                                            size="sm"
                                            className="poph-attach-chip__retry"
                                            onClick={() => onRetry(item.id)}
                                        >
                                            {t("conversation.files.retry")}
                                        </SofaButton>
                                    )}
                                    <SofaIconButton
                                        size={32}
                                        className="poph-attach-chip__remove"
                                        label={removeLabel}
                                        title={removeLabel}
                                        onClick={() => onRemove(item.id)}
                                    >
                                        <IconClose size={12} aria-hidden="true" />
                                    </SofaIconButton>
                                </div>
                                {item.reason !== null && item.status !== "uploading" && (
                                    <p className="poph-attach-chip__reason" role="alert">
                                        {reasonText(item.reason, item.name, t)}
                                    </p>
                                )}
                            </li>
                        );
                    })}
                </ul>
            )}
            {notice !== null && (
                <p className="poph-attach-queue__notice" role="alert">
                    {reasonText(notice, "", t)}
                </p>
            )}
        </div>
    );
}
