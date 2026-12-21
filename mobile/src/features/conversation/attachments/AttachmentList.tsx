import { useState } from "react";
import { Image, Pressable, View } from "react-native";
import type { ConversationAttachment } from "@console/api/conversation";
import { formatFileSize, isImageAttachment } from "@console/api/conversationFiles";
import { useI18n } from "../../../i18n";
import { IconFile } from "../../../icons";
import { radii, spacing, useTheme } from "../../../theme";
import { AppText, Button, Skeleton } from "../../../ui";
import { downloadAttachmentSource, useAttachmentSource } from "./attachmentSource";

export type AttachmentListProps = {
    orgId: string;
    conversationId: string;
    attachments: ConversationAttachment[];
};

function AttachmentItem({
    attachment,
    orgId,
    conversationId,
}: {
    attachment: ConversationAttachment;
    orgId: string;
    conversationId: string;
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
    const [downloading, setDownloading] = useState(false);
    const name = attachment.name ?? translate("conversation.attachmentName");
    const size = formatFileSize(attachment.sizeBytes);
    const image = isImageAttachment(attachment);
    const failed = !validId || source.status === "error" || manualError;
    const loading = !failed && source.status !== "ready";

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

    const fileBody = (
        <View
            style={{
                flexDirection: "row",
                alignItems: "center",
                gap: spacing.md,
                minWidth: 0,
            }}
        >
            <IconFile size={15} color={tokens.popTextMuted} />
            <AppText
                testID={`attachment-name-${attachment.id}`}
                variant="labelMd"
                tone="primary"
                numberOfLines={1}
                style={{ flexShrink: 1 }}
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
            {failed && !image ? (
                <View
                    testID={`attachment-error-${attachment.id}`}
                    role="alert"
                    style={{
                        flex: 1,
                        flexDirection: "row",
                        flexWrap: "wrap",
                        alignItems: "center",
                        justifyContent: "flex-end",
                        gap: spacing.xs,
                    }}
                >
                    <AppText variant="bodySm" tone="danger">
                        {translate("conversation.files.fileUnavailable")}
                    </AppText>
                    <Button
                        testID={`attachment-retry-${attachment.id}`}
                        variant="subtle"
                        size="sm"
                        onPress={retry}
                    >
                        {translate("conversation.files.retry")}
                    </Button>
                </View>
            ) : null}
            {failed ? null : (
                <Button
                    testID={`attachment-download-${attachment.id}`}
                    variant="secondary"
                    size="sm"
                    loading={downloading}
                    accessibilityLabel={translate("conversation.downloadAttachment")}
                    accessibilityHint={
                        downloading ? translate("conversation.files.downloading", { name }) : undefined
                    }
                    onPress={() => void download()}
                    style={{ marginLeft: "auto", flexShrink: 0 }}
                >
                    {translate("conversation.downloadAttachment")}
                </Button>
            )}
        </View>
    );

    if (image) {
        const uri = source.url;
        const imageSource =
            uri === null
                ? null
                : {
                      uri,
                      ...(source.headers === undefined ? {} : { headers: source.headers }),
                  };
        return (
            <View
                ref={source.targetRef}
                testID={`attachment-image-card-${attachment.id}`}
                style={{
                    gap: spacing.md,
                    paddingHorizontal: spacing.md,
                    paddingVertical: spacing.md,
                    borderRadius: radii.item,
                    borderWidth: failed ? 1 : 0,
                    borderColor: failed ? tokens.popDangerLine : undefined,
                    backgroundColor: failed ? tokens.popDangerSoft : tokens.popSurfaceRaised,
                }}
            >
                {failed ? (
                    <View
                        testID={`attachment-image-error-${attachment.id}`}
                        role="alert"
                        style={{
                            alignItems: "center",
                            gap: spacing.md,
                            paddingVertical: spacing.lg,
                        }}
                    >
                        <AppText variant="bodySm" tone="danger">
                            {translate("conversation.files.fileUnavailable")}
                        </AppText>
                        <Button
                            testID={`attachment-image-retry-${attachment.id}`}
                            variant="subtle"
                            size="sm"
                            onPress={retry}
                        >
                            {translate("conversation.files.retry")}
                        </Button>
                    </View>
                ) : loading || imageSource === null ? (
                    <View
                        testID={`attachment-image-loading-${attachment.id}`}
                        accessible
                        accessibilityLabel={translate("conversation.files.imageLoading", {
                            name,
                        })}
                        accessibilityState={{ busy: true }}
                    >
                        <Skeleton width={220} height={165} radius="item" />
                    </View>
                ) : (
                    <Pressable
                        testID={`attachment-image-button-${attachment.id}`}
                        accessibilityRole="button"
                        accessibilityLabel={translate("conversation.files.imagePreviewLabel", {
                            name,
                        })}
                        onPress={() => void download()}
                        style={{
                            width: 220,
                            height: 165,
                            maxWidth: "100%",
                            borderRadius: radii.item,
                            borderWidth: 1,
                            borderColor: tokens.popLine,
                            overflow: "hidden",
                            alignItems: "center",
                            justifyContent: "center",
                            backgroundColor: tokens.popSurfaceCard,
                        }}
                    >
                        <Image
                            testID={`attachment-image-${attachment.id}`}
                            accessibilityLabel={name}
                            source={imageSource}
                            resizeMode="contain"
                            onError={() => setManualError(true)}
                            style={{ width: "100%", height: "100%" }}
                        />
                    </Pressable>
                )}
                {fileBody}
            </View>
        );
    }

    return (
        <View
            ref={source.targetRef}
            testID={`attachment-file-${attachment.id}`}
            style={{
                paddingHorizontal: spacing.md,
                paddingVertical: spacing.md,
                borderRadius: radii.item,
                borderWidth: failed ? 1 : 0,
                borderColor: failed ? tokens.popDangerLine : undefined,
                backgroundColor: failed ? tokens.popDangerSoft : tokens.popSurfaceRaised,
            }}
        >
            {fileBody}
        </View>
    );
}

export function AttachmentList({ orgId, conversationId, attachments }: AttachmentListProps) {
    if (attachments.length === 0) return null;
    return (
        <View style={{ gap: spacing.sm }}>
            {attachments.map((attachment, index) => (
                <AttachmentItem
                    key={`${attachment.id}-${index}`}
                    attachment={attachment}
                    orgId={orgId}
                    conversationId={conversationId}
                />
            ))}
        </View>
    );
}
