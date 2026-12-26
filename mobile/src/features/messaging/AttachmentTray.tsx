import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { View } from "react-native";
import * as DocumentPicker from "expo-document-picker";
import Svg, { Path } from "react-native-svg";
import {
    ACCEPTED_FILE_MIME_TYPES,
    CAPTION_MAX_CHARS,
    MAX_FILES_PER_SEND,
    formatFileLimit,
    formatFileSize,
    isAcceptedFileType,
    isAbortError,
    type UploadProgressHandler,
} from "@console/api/conversationFiles";
import { newClientMessageId } from "@console/components/inbox/conversationData";
import { useI18n } from "../../i18n";
import { IconClose } from "../../icons";
import { radii, spacing, useTheme } from "../../theme";
import { AppText, Button, IconButton } from "../../ui";

export type PickedAttachment = {
    name: string;
    size: number;
    mime: string;
    uri: string;
    file?: File;
};

export type AttachmentUploadRequest = {
    file: PickedAttachment;
    clientMessageId: string;
    caption: string;
    replyToMessageId?: string | null;
    onProgress: (percent: number) => void;
    signal: AbortSignal;
};

export type AttachmentUploadHandler = (request: AttachmentUploadRequest) => Promise<unknown>;

export type ConversationUploadInput = {
    orgId: string;
    conversationId: string;
    file: PickedAttachment;
    clientMessageId: string;
    caption?: string;
    replyToMessageId?: string | null;
    ifMatch?: number;
    onProgress?: UploadProgressHandler;
    signal?: AbortSignal;
};

export type InternalUploadInput = Omit<ConversationUploadInput, "ifMatch">;

export type AttachmentQueueReason =
    | { kind: "too_large"; limit: number }
    | { kind: "type_not_accepted" }
    | { kind: "storage_unavailable" }
    | { kind: "upload_failed" }
    | { kind: "queue_full" };

export type AttachmentQueueStatus = "queued" | "rejected" | "uploading" | "failed";

export type AttachmentQueueItem = {
    id: string;
    file: PickedAttachment;
    name: string;
    size: number;
    mime: string;
    clientMessageId: string;
    status: AttachmentQueueStatus;
    progress: number;
    caption: string;
    replyToMessageId: string | null;
    reason: AttachmentQueueReason | null;
};

export type PickAttachmentsOptions = {
    multiple?: boolean;
};

export async function pickAttachments(
    options: PickAttachmentsOptions = {},
): Promise<PickedAttachment[]> {
    const result = await DocumentPicker.getDocumentAsync({
        type: [...ACCEPTED_FILE_MIME_TYPES],
        multiple: options.multiple ?? true,
        copyToCacheDirectory: false,
        base64: false,
    });
    if (result.canceled || !Array.isArray(result.assets)) return [];
    return result.assets.map((asset) => {
        const reported = typeof asset.size === "number" && Number.isFinite(asset.size);
        const fromFile = asset.file?.size;
        const size = reported
            ? Math.max(0, Math.trunc(asset.size ?? 0))
            : typeof fromFile === "number" && Number.isFinite(fromFile)
              ? Math.max(0, Math.trunc(fromFile))
              : 0;
        return {
            name: asset.name,
            size,
            mime: asset.mimeType ?? asset.file?.type ?? "",
            uri: asset.uri,
            file: asset.file,
        };
    });
}

export function PaperclipIcon({
    size = 20,
    color = "currentColor",
}: {
    size?: number;
    color?: string;
}): ReactNode {
    return (
        <Svg
            width={size}
            height={size}
            viewBox="0 0 24 24"
            fill="none"
            stroke={color}
            strokeWidth={1.8}
            strokeLinecap="round"
            strokeLinejoin="round"
        >
            <Path d="m21.44 11.05-9.19 9.19a6 6 0 0 1-8.49-8.49l8.57-8.57A4 4 0 1 1 18 8.84l-8.59 8.57a2 2 0 0 1-2.83-2.83l8.49-8.48" />
        </Svg>
    );
}

export type UseAttachmentQueueOptions = {
    enabled: boolean;
    maxFileBytes: number;
    resetKey?: string;
    text: string;
    replyToMessageId?: string | null;
    onUpload: AttachmentUploadHandler;
    onSendText?: (text: string) => boolean | Promise<boolean>;
    onTextConsumed?: (sentText: string) => void;
    onReplyConsumed?: (replyToMessageId: string) => void;
};

export type AttachmentQueueState = {
    items: AttachmentQueueItem[];
    uploading: boolean;
    notice: AttachmentQueueReason | null;
    hasRejected: boolean;
    hasFiles: boolean;
    pick: () => Promise<void>;
    addFiles: (files: PickedAttachment[]) => void;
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
    return { kind: "upload_failed" };
}

export function attachmentReasonText(
    reason: AttachmentQueueReason,
    name: string,
    translate: ReturnType<typeof useI18n>["translate"],
): string {
    switch (reason.kind) {
        case "too_large":
            return translate("conversation.files.tooLarge", {
                limit: formatFileLimit(reason.limit),
            });
        case "type_not_accepted":
            return translate("conversation.files.typeNotAccepted");
        case "storage_unavailable":
            return translate("conversation.files.storageUnavailable");
        case "upload_failed":
            return translate("conversation.files.uploadFailed", { name });
        case "queue_full":
            return translate("conversation.files.queueFull");
    }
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
}: UseAttachmentQueueOptions): AttachmentQueueState {
    const [items, setItems] = useState<AttachmentQueueItem[]>([]);
    const [uploading, setUploading] = useState(false);
    const [notice, setNotice] = useState<AttachmentQueueReason | null>(null);
    const itemsRef = useRef<AttachmentQueueItem[]>([]);
    const uploadingRef = useRef(false);
    const pickingRef = useRef(false);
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
    const usedReplyRef = useRef<string | null>(null);
    const lastReplyPropRef = useRef<string | null>(replyToMessageId);
    if (lastReplyPropRef.current !== replyToMessageId) {
        lastReplyPropRef.current = replyToMessageId;
        if (replyToMessageId === null || usedReplyRef.current !== replyToMessageId) {
            usedReplyRef.current = null;
        }
    } else if (replyToMessageId === null) {
        usedReplyRef.current = null;
    }
    const onReplyConsumedRef = useRef(onReplyConsumed);
    onReplyConsumedRef.current = onReplyConsumed;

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
        (files: PickedAttachment[]) => {
            if (!enabled || files.length === 0) return;
            const next = [...itemsRef.current];
            let full = false;
            for (const file of files) {
                if (next.length >= MAX_FILES_PER_SEND) {
                    full = true;
                    continue;
                }
                const reason: AttachmentQueueReason | null =
                    file.size > maxFileBytesRef.current
                        ? { kind: "too_large", limit: maxFileBytesRef.current }
                        : !isAcceptedFileType({ name: file.name, type: file.mime })
                          ? { kind: "type_not_accepted" }
                          : null;
                next.push({
                    id: localId(),
                    file,
                    name: file.name,
                    size: file.size,
                    mime: file.mime,
                    clientMessageId: newClientMessageId(),
                    status: reason === null ? "queued" : "rejected",
                    progress: 0,
                    caption: "",
                    replyToMessageId: null,
                    reason,
                });
            }
            commitItems(next);
            setNoticeSafe(full ? { kind: "queue_full" } : null);
        },
        [commitItems, enabled, setNoticeSafe],
    );

    const pick = useCallback(async () => {
        if (!enabled || pickingRef.current) return;
        pickingRef.current = true;
        try {
            const files = await pickAttachments({ multiple: true });
            if (files.length === 0) return;
            addFiles(files);
        } catch {
            return;
        } finally {
            pickingRef.current = false;
        }
    }, [addFiles, enabled]);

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
        const replyId =
            replyToMessageIdRef.current !== null &&
            replyToMessageIdRef.current !== usedReplyRef.current
                ? replyToMessageIdRef.current
                : null;
        const prepared = itemsRef.current.map((item) => {
            if (item.id !== firstId) return item;
            return {
                ...item,
                caption: captionText !== "" ? captionText : item.caption,
                replyToMessageId:
                    item.replyToMessageId !== null
                        ? item.replyToMessageId
                        : replyId !== null && replyId !== ""
                          ? replyId
                          : null,
            };
        });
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
                await onUploadRef.current({
                    file: item.file,
                    clientMessageId: item.clientMessageId,
                    caption,
                    replyToMessageId: item.replyToMessageId,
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
                });
                controllersRef.current.delete(itemId);
                commitItems(itemsRef.current.filter((candidate) => candidate.id !== itemId));
                if (item.replyToMessageId !== null && item.replyToMessageId !== "") {
                    usedReplyRef.current = item.replyToMessageId;
                    onReplyConsumedRef.current?.(item.replyToMessageId);
                }
                if (itemId === firstId && captionText !== "") {
                    onTextConsumedRef.current?.(captionText);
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
                failed = true;
                break;
            }
        }
        if (!aborted && !failed && trailingText !== "") {
            const sent = (await onSendTextRef.current?.(trailingText)) ?? false;
            if (sent) onTextConsumedRef.current?.(trailingText);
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
        pick,
        addFiles,
        remove,
        retry,
        send,
    };
}

export type AttachmentTrayProps = {
    items: readonly AttachmentQueueItem[];
    maxFileBytes: number;
    notice: AttachmentQueueReason | null;
    onRemove: (id: string) => void;
    onRetry: (id: string) => void;
    testID?: string;
};

export function AttachmentTray({
    items,
    maxFileBytes,
    notice,
    onRemove,
    onRetry,
    testID = "attachment-tray",
}: AttachmentTrayProps) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    if (items.length === 0 && notice === null) return null;
    return (
        <View
            testID={testID}
            style={{
                backgroundColor: tokens.popSurfacePanel,
                paddingHorizontal: spacing.md,
                paddingTop: spacing.sm,
                paddingBottom: spacing.xs,
                gap: spacing.xs,
            }}
        >
            {items.length > 0 ? (
                <View
                    style={{
                        flexDirection: "row",
                        alignItems: "center",
                        justifyContent: "space-between",
                        flexWrap: "wrap",
                        gap: spacing.sm,
                    }}
                >
                    <AppText variant="labelCaps" tone="muted">
                        {translate("conversation.files.queueLabel")}
                    </AppText>
                    <AppText variant="bodySm" tone="muted">
                        {translate("conversation.files.queueHint", {
                            limit: formatFileLimit(maxFileBytes),
                        })}
                    </AppText>
                </View>
            ) : null}
            {items.map((item) => {
                const uploadingItem = item.status === "uploading";
                const removeLabel = uploadingItem
                    ? translate("conversation.files.cancelUpload", { name: item.name })
                    : translate("conversation.removeAttachment", { name: item.name });
                const size = formatFileSize(item.size);
                return (
                    <View
                        key={item.id}
                        testID={`${testID}-item-${item.id}`}
                        style={{
                            backgroundColor: tokens.popSurfaceCard,
                            borderRadius: radii.item,
                            paddingLeft: spacing.md,
                            paddingRight: spacing.xs,
                            paddingVertical: spacing.xs,
                            gap: spacing.xs,
                        }}
                    >
                        <View
                            style={{
                                flexDirection: "row",
                                alignItems: "center",
                                gap: spacing.sm,
                            }}
                        >
                            <PaperclipIcon size={14} color={tokens.popTextMuted} />
                            <View style={{ flex: 1, minWidth: 0 }}>
                                <AppText
                                    testID={`${testID}-name-${item.id}`}
                                    variant="labelMd"
                                    tone="primary"
                                    numberOfLines={1}
                                >
                                    {item.name}
                                </AppText>
                                {size === "" ? null : (
                                    <AppText
                                        testID={`${testID}-size-${item.id}`}
                                        variant="monoBody"
                                        tone="muted"
                                        style={{ fontSize: 11, lineHeight: 14 }}
                                    >
                                        {size}
                                    </AppText>
                                )}
                            </View>
                            <IconButton
                                testID={`${testID}-remove-${item.id}`}
                                label={removeLabel}
                                variant="ghost"
                                onPress={() => onRemove(item.id)}
                            >
                                <IconClose size={16} />
                            </IconButton>
                        </View>
                        {uploadingItem ? (
                            <View
                                testID={`${testID}-progress-${item.id}`}
                                accessibilityRole="progressbar"
                                accessibilityLabel={translate("conversation.files.uploading", {
                                    name: item.name,
                                    percent: item.progress,
                                })}
                                accessibilityValue={{ min: 0, max: 100, now: item.progress }}
                                style={{
                                    flexDirection: "row",
                                    alignItems: "center",
                                    gap: spacing.sm,
                                    paddingLeft: spacing.lg,
                                    paddingRight: spacing.sm,
                                    paddingBottom: spacing.xs,
                                }}
                            >
                                <View
                                    style={{
                                        flex: 1,
                                        height: 4,
                                        borderRadius: 2,
                                        backgroundColor: tokens.popNeutralFill,
                                        overflow: "hidden",
                                    }}
                                >
                                    <View
                                        testID={`${testID}-progress-bar-${item.id}`}
                                        style={{
                                            width: `${item.progress}%`,
                                            height: 4,
                                            borderRadius: 2,
                                            backgroundColor: tokens.popAccent,
                                        }}
                                    />
                                </View>
                                <AppText
                                    testID={`${testID}-percent-${item.id}`}
                                    variant="monoBody"
                                    tone="muted"
                                    style={{ fontSize: 11, lineHeight: 14 }}
                                >
                                    {`${item.progress}%`}
                                </AppText>
                            </View>
                        ) : null}
                        {item.reason !== null && item.status !== "uploading" ? (
                            <View
                                style={{
                                    flexDirection: "row",
                                    alignItems: "center",
                                    flexWrap: "wrap",
                                    gap: spacing.sm,
                                    paddingLeft: spacing.lg,
                                    paddingRight: spacing.xs,
                                }}
                            >
                                <View
                                    testID={`${testID}-reason-${item.id}`}
                                    role="alert"
                                    accessibilityLiveRegion="assertive"
                                    style={{ flex: 1, minWidth: 120 }}
                                >
                                    <AppText variant="bodySm" tone="danger">
                                        {attachmentReasonText(item.reason, item.name, translate)}
                                    </AppText>
                                </View>
                                {item.status === "failed" ? (
                                    <Button
                                        testID={`${testID}-retry-${item.id}`}
                                        variant="subtle"
                                        size="sm"
                                        onPress={() => onRetry(item.id)}
                                    >
                                        {translate("conversation.files.retry")}
                                    </Button>
                                ) : null}
                            </View>
                        ) : null}
                    </View>
                );
            })}
            {notice !== null ? (
                <View
                    testID={`${testID}-notice`}
                    role="alert"
                    accessibilityLiveRegion="assertive"
                >
                    <AppText variant="bodySm" tone="danger">
                        {attachmentReasonText(notice, "", translate)}
                    </AppText>
                </View>
            ) : null}
        </View>
    );
}
