import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { Image, Platform, Pressable, View } from "react-native";
import type { ConversationAttachment } from "@console/api/conversation";
import { formatFileSize, isImageAttachment } from "@console/api/conversationFiles";
import { useI18n } from "../../../i18n";
import { IconAlertCircle, IconFile } from "../../../icons";
import { controlBackground, radii, spacing, useTheme } from "../../../theme";
import { AppText, Button, Skeleton } from "../../../ui";
import { ImageViewer } from "./ImageViewer";
import { downloadAttachmentSource, useAttachmentSource } from "./attachmentSource";
import {
    IMAGE_GAP,
    IMAGE_MARGIN,
    IMAGE_RADIUS,
    cacheImageSize,
    dimensionsFromLoadEvent,
    getCachedImageSize,
    imageErrorLayout,
    imageLayout,
    type ImageDimensions,
} from "./imageLayout";

export type AttachmentListProps = {
    orgId: string;
    conversationId: string;
    attachments: ConversationAttachment[];
    innerWidth?: number | null;
    authorName?: string;
    timeLabel?: string;
    caption?: ReactNode;
};

function FileAttachmentItem({
    attachment,
    orgId,
    conversationId,
}: {
    attachment: ConversationAttachment;
    orgId: string;
    conversationId: string;
}) {
    const { translate } = useI18n();
    const { tokens, mode } = useTheme();
    const validId = attachment.id !== "" && !attachment.id.startsWith("attachment-");
    const source = useAttachmentSource({
        orgId,
        conversationId,
        attachmentId: attachment.id,
        enabled: validId,
    });
    const [manualError, setManualError] = useState(false);
    const [downloading, setDownloading] = useState(false);
    const name = attachment.name ?? translate("conversation.attachmentName");
    const size = formatFileSize(attachment.sizeBytes);
    const failed = !validId || source.status === "error" || manualError;

    const retry = () => {
        setManualError(false);
        if (validId) source.retry();
    };

    const download = async () => {
        if (downloading || failed) return;
        setDownloading(true);
        try {
            await downloadAttachmentSource({
                orgId,
                conversationId,
                attachmentId: attachment.id,
                name,
                source,
            });
        } catch {
            setManualError(true);
        } finally {
            setDownloading(false);
        }
    };

    return (
        <View
            ref={source.targetRef}
            testID={`attachment-file-${attachment.id}`}
            style={{
                maxWidth: "100%",
                minWidth: 0,
                paddingHorizontal: spacing.md,
                paddingVertical: spacing.md,
                borderRadius: radii.item,
                backgroundColor: failed
                    ? tokens.popDangerSoft
                    : controlBackground("card", mode, "rest"),
            }}
        >
            <View
                style={{
                    flexDirection: "row",
                    alignItems: "center",
                    gap: spacing.md,
                    maxWidth: "100%",
                    minWidth: 0,
                    flexShrink: 1,
                }}
            >
                <IconFile size={15} color={tokens.popTextMuted} />
                <AppText
                    testID={`attachment-name-${attachment.id}`}
                    variant="labelMd"
                    tone="primary"
                    numberOfLines={1}
                    style={{ flexShrink: 1, minWidth: 0 }}
                >
                    {name}
                </AppText>
                {size === "" ? null : (
                    <AppText
                        variant="monoBody"
                        tone="muted"
                        style={{ fontSize: 11, lineHeight: 14, flexShrink: 0 }}
                    >
                        {size}
                    </AppText>
                )}
                {failed ? (
                    <View
                        testID={`attachment-error-${attachment.id}`}
                        role="alert"
                        style={{
                            flexShrink: 1,
                            minWidth: 0,
                            flexDirection: "row",
                            flexWrap: "wrap",
                            alignItems: "center",
                            justifyContent: "flex-end",
                            gap: spacing.xs,
                            marginLeft: "auto",
                        }}
                    >
                        <AppText
                            variant="bodySm"
                            tone="danger"
                            numberOfLines={1}
                            style={{ flexShrink: 1, minWidth: 0 }}
                        >
                            {translate("conversation.files.fileUnavailable")}
                        </AppText>
                        <Button
                            testID={`attachment-retry-${attachment.id}`}
                            variant="subtle"
                            size="sm"
                            onPress={retry}
                            style={{ flexShrink: 0 }}
                        >
                            {translate("conversation.files.retry")}
                        </Button>
                    </View>
                ) : (
                    <Button
                        testID={`attachment-download-${attachment.id}`}
                        variant="secondary"
                        size="sm"
                        loading={downloading}
                        accessibilityLabel={translate("conversation.downloadAttachment")}
                        accessibilityHint={
                            downloading
                                ? translate("conversation.files.downloading", { name })
                                : undefined
                        }
                        onPress={() => void download()}
                        style={{ marginLeft: "auto", flexShrink: 0 }}
                    >
                        {translate("conversation.downloadAttachment")}
                    </Button>
                )}
            </View>
        </View>
    );
}

function ImageAttachmentItem({
    attachment,
    orgId,
    conversationId,
    availableWidth,
    authorName,
    timeLabel,
    onWidth,
}: {
    attachment: ConversationAttachment;
    orgId: string;
    conversationId: string;
    availableWidth?: number;
    authorName?: string;
    timeLabel?: string;
    onWidth: (id: string, width: number) => void;
}) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const validId = attachment.id !== "" && !attachment.id.startsWith("attachment-");
    const source = useAttachmentSource({
        orgId,
        conversationId,
        attachmentId: attachment.id,
        enabled: validId,
    });
    const [manualError, setManualError] = useState(false);
    const [loaded, setLoaded] = useState(false);
    const [attempt, setAttempt] = useState(0);
    const [dimensions, setDimensions] = useState<ImageDimensions | null>(() =>
        getCachedImageSize(attachment.id),
    );
    const [viewerOpen, setViewerOpen] = useState(false);
    const triggerRef = useRef<unknown>(null);
    const wasOpen = useRef(false);
    const name = attachment.name ?? translate("conversation.attachmentName");
    const failed = !validId || source.status === "error" || manualError;
    const layout = imageLayout({
        naturalWidth: dimensions?.width,
        naturalHeight: dimensions?.height,
        innerWidth: availableWidth,
    });
    const errorLayout = imageErrorLayout(availableWidth);
    const width = failed ? errorLayout.width : layout.width;
    const height = failed ? errorLayout.height : layout.height;
    const readySource = source.status === "ready" && source.url !== null;
    const showSkeleton = !failed && (!readySource || !loaded);
    const imageSource =
        source.url === null
            ? null
            : {
                  uri: source.url,
                  ...(source.headers === undefined ? {} : { headers: source.headers }),
              };

    useEffect(() => {
        onWidth(attachment.id, width);
    }, [attachment.id, onWidth, width]);

    useEffect(() => {
        if (viewerOpen) {
            wasOpen.current = true;
            return;
        }
        if (!wasOpen.current) return;
        wasOpen.current = false;
        const node = triggerRef.current as { focus?: () => void } | null;
        node?.focus?.();
    }, [viewerOpen]);

    const retry = () => {
        setManualError(false);
        setLoaded(false);
        setAttempt((value) => value + 1);
        setDimensions(getCachedImageSize(attachment.id));
        if (validId) source.retry();
    };

    const handleLoad = (event: unknown) => {
        const next = dimensionsFromLoadEvent(event);
        if (next !== null) {
            setDimensions(next);
            cacheImageSize(attachment.id, next);
            setLoaded(true);
            return;
        }
        setLoaded(true);
        if (Platform.OS === "web" && source.url !== null) {
            Image.getSize(
                source.url,
                (width, height) => {
                    if (width <= 0 || height <= 0) return;
                    const measured = { width, height };
                    setDimensions(measured);
                    cacheImageSize(attachment.id, measured);
                },
                () => undefined,
            );
        }
    };

    return (
        <>
        <View
            ref={source.targetRef}
            testID={`attachment-image-card-${attachment.id}`}
            style={{
                width,
                maxWidth: "100%",
                minWidth: 0,
                borderRadius: IMAGE_RADIUS,
                overflow: "hidden",
                backgroundColor: failed ? tokens.popDangerSoft : tokens.popSurfaceCard,
            }}
        >
            {failed ? (
                <View
                    testID={`attachment-image-error-${attachment.id}`}
                    role="alert"
                    style={{
                        width: errorLayout.width,
                        height: errorLayout.height,
                        paddingHorizontal: spacing.sm,
                        alignItems: "center",
                        justifyContent: "center",
                        gap: spacing.xs,
                    }}
                >
                    <IconAlertCircle size={20} color={tokens.popDanger} />
                    <AppText variant="bodySm" tone="danger" align="center" numberOfLines={2}>
                        {translate("conversation.imageLoadError")}
                    </AppText>
                    <Button
                        testID={`attachment-image-retry-${attachment.id}`}
                        variant="subtle"
                        size="sm"
                        onPress={retry}
                    >
                        {translate("conversation.imageRetry")}
                    </Button>
                </View>
            ) : (
                <Pressable
                    ref={(node) => {
                        triggerRef.current = node;
                    }}
                    testID={`attachment-image-button-${attachment.id}`}
                    accessibilityRole="button"
                    accessibilityLabel={translate("conversation.files.imagePreviewLabel", {
                        name,
                    })}
                    onPress={() => setViewerOpen(true)}
                    style={{
                        width: layout.width,
                        height: layout.height,
                        alignItems: "center",
                        justifyContent: "center",
                    }}
                >
                    {readySource && imageSource !== null ? (
                        <Image
                            key={`${attachment.id}-${attempt}`}
                            testID={`attachment-image-${attachment.id}`}
                            accessibilityLabel={name}
                            source={imageSource}
                            resizeMode={layout.resizeMode}
                            onLoad={handleLoad}
                            onError={() => setManualError(true)}
                            style={{
                                width: layout.width,
                                height: layout.height,
                                opacity: loaded ? 1 : 0,
                            }}
                        />
                    ) : null}
                    {showSkeleton ? (
                        <View
                            testID={`attachment-image-loading-${attachment.id}`}
                            accessible
                            accessibilityLabel={translate("conversation.files.imageLoading", {
                                name,
                            })}
                            accessibilityState={{ busy: true }}
                            style={{
                                position: "absolute",
                                top: 0,
                                right: 0,
                                bottom: 0,
                                left: 0,
                            }}
                        >
                            <Skeleton width="100%" height="100%" radius={IMAGE_RADIUS} />
                        </View>
                    ) : null}
                </Pressable>
            )}
        </View>
        {viewerOpen ? (
            <ImageViewer
                visible={viewerOpen}
                onClose={() => setViewerOpen(false)}
                orgId={orgId}
                conversationId={conversationId}
                attachment={attachment}
                authorName={authorName ?? "—"}
                timeLabel={timeLabel ?? ""}
            />
        ) : null}
        </>
    );
}

export function AttachmentList({
    orgId,
    conversationId,
    attachments,
    innerWidth,
    authorName,
    timeLabel,
    caption,
}: AttachmentListProps) {
    const [widths, setWidths] = useState<Record<string, number>>({});
    const reportWidth = useCallback((id: string, width: number) => {
        setWidths((current) => (current[id] === width ? current : { ...current, [id]: width }));
    }, []);
    if (attachments.length === 0) return null;
    const images = attachments.filter((attachment) => isImageAttachment(attachment));
    const files = attachments.filter((attachment) => !isImageAttachment(attachment));
    if (images.length === 0) {
        return (
            <View style={{ gap: spacing.sm, maxWidth: "100%", minWidth: 0 }}>
                {attachments.map((attachment, index) => (
                    <FileAttachmentItem
                        key={`${attachment.id}-${index}`}
                        attachment={attachment}
                        orgId={orgId}
                        conversationId={conversationId}
                    />
                ))}
            </View>
        );
    }
    const availableWidth =
        innerWidth === undefined || innerWidth === null
            ? undefined
            : Math.max(1, innerWidth - 2 * IMAGE_MARGIN);
    const fallbackWidth = imageLayout({ innerWidth: availableWidth }).width;
    const captionWidth = images.reduce((maximum, attachment) => {
        const reported = widths[attachment.id];
        return Math.max(maximum, reported ?? fallbackWidth);
    }, 0);
    return (
        <View style={{ maxWidth: "100%", minWidth: 0 }}>
            <View
                style={{
                    padding: IMAGE_MARGIN,
                    gap: IMAGE_GAP,
                    alignItems: "flex-start",
                    maxWidth: "100%",
                    minWidth: 0,
                }}
            >
                {images.map((attachment, index) => (
                    <ImageAttachmentItem
                        key={`${attachment.id}-${index}`}
                        attachment={attachment}
                        orgId={orgId}
                        conversationId={conversationId}
                        availableWidth={availableWidth}
                        authorName={authorName}
                        timeLabel={timeLabel}
                        onWidth={reportWidth}
                    />
                ))}
                {caption === undefined ? null : (
                    <View
                        testID={`attachment-caption-${images[0]?.id ?? ""}`}
                        style={{ width: captionWidth, maxWidth: "100%", minWidth: 0 }}
                    >
                        {caption}
                    </View>
                )}
            </View>
            {files.length > 0 ? (
                <View
                    style={{
                        gap: spacing.sm,
                        paddingHorizontal: IMAGE_MARGIN,
                        paddingBottom: IMAGE_MARGIN,
                        maxWidth: "100%",
                        minWidth: 0,
                    }}
                >
                    {files.map((attachment, index) => (
                        <FileAttachmentItem
                            key={`${attachment.id}-${index}`}
                            attachment={attachment}
                            orgId={orgId}
                            conversationId={conversationId}
                        />
                    ))}
                </View>
            ) : null}
        </View>
    );
}
