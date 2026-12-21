import { useState } from "react";
import { View } from "react-native";
import type { ConversationAttachment } from "@console/api/conversation";
import { formatFileSize } from "@console/api/conversationFiles";
import { useI18n } from "../../i18n";
import { IconDownload, IconFile } from "../../icons";
import { spacing, useTheme } from "../../theme";
import { AppText, Button, IconButton, Surface } from "../../ui";
import { downloadAttachmentSource, useAttachmentSource } from "../conversation/attachments";

export type DetailsAttachmentRowProps = {
    orgId: string;
    conversationId: string;
    attachment: ConversationAttachment;
};

function DetailsAttachmentRow({
    orgId,
    conversationId,
    attachment,
}: DetailsAttachmentRowProps) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const label = attachment.name ?? translate("conversation.attachmentName");
    const size = formatFileSize(attachment.sizeBytes);
    const validId = attachment.id !== "" && !attachment.id.startsWith("attachment-");
    const source = useAttachmentSource({
        orgId,
        conversationId,
        attachmentId: attachment.id,
        enabled: validId,
    });
    const [status, setStatus] = useState<"idle" | "downloading" | "error">(
        validId ? "idle" : "error",
    );
    const download = async () => {
        if (!validId || status === "downloading") return;
        setStatus("downloading");
        try {
            await downloadAttachmentSource({
                orgId,
                conversationId,
                attachmentId: attachment.id,
                name: label,
                source,
            });
            setStatus("idle");
        } catch {
            setStatus("error");
        }
    };
    return (
        <View
            testID={`details-attachment-${attachment.id}`}
            style={{
                flexDirection: "row",
                alignItems: "center",
                gap: spacing.md,
                minHeight: 44,
                paddingVertical: spacing.sm,
            }}
        >
            <IconFile size={15} color={tokens.popTextMuted} />
            <View style={{ flex: 1, minWidth: 0, gap: spacing.micro }}>
                <AppText
                    testID={`details-attachment-name-${attachment.id}`}
                    variant="labelMd"
                    tone="primary"
                    numberOfLines={1}
                >
                    {label}
                </AppText>
                {size === "" ? null : (
                    <AppText
                        variant="monoBody"
                        tone="muted"
                        style={{ fontSize: 11, lineHeight: 14 }}
                    >
                        {size}
                    </AppText>
                )}
            </View>
            {status === "error" ? (
                <View
                    style={{
                        flexDirection: "row",
                        alignItems: "center",
                        gap: spacing.sm,
                        flexShrink: 0,
                    }}
                >
                    <AppText
                        testID={`details-attachment-error-${attachment.id}`}
                        role="alert"
                        variant="bodySm"
                        tone="danger"
                    >
                        {translate("conversation.files.fileUnavailable")}
                    </AppText>
                    <Button
                        testID={`details-attachment-retry-${attachment.id}`}
                        variant="subtle"
                        size="sm"
                        onPress={() => void download()}
                    >
                        {translate("conversation.files.retry")}
                    </Button>
                </View>
            ) : (
                <IconButton
                    testID={`details-attachment-download-${attachment.id}`}
                    label={translate("conversation.downloadAttachment")}
                    variant="subtle"
                    loading={status === "downloading"}
                    accessibilityHint={
                        status === "downloading"
                            ? translate("conversation.files.downloading", { name: label })
                            : undefined
                    }
                    onPress={() => void download()}
                >
                    <IconDownload size={16} />
                </IconButton>
            )}
        </View>
    );
}

export type DetailsContextSectionProps = {
    orgId: string;
    conversationId: string;
    summary: string | null;
    attachments: ConversationAttachment[];
};

export function DetailsContextSection({
    orgId,
    conversationId,
    summary,
    attachments,
}: DetailsContextSectionProps) {
    const { translate } = useI18n();
    const summaryText = summary?.trim() ?? "";
    const hasSummary = summaryText !== "";
    return (
        <View testID="details-section-context" style={{ gap: spacing.lg }}>
            <AppText variant="labelCaps" tone="muted" accessibilityRole="header">
                {translate("conversation.sectionContext")}
            </AppText>
            <Surface tone="card" rounded="card" padding="lg" style={{ gap: spacing.md }}>
                {!hasSummary && attachments.length === 0 ? (
                    <AppText
                        testID="details-context-empty"
                        variant="bodyMd"
                        tone="secondary"
                    >
                        {translate("conversation.contextEmpty")}
                    </AppText>
                ) : (
                    <>
                        {hasSummary ? (
                            <AppText
                                testID="details-context-summary"
                                variant="bodyMd"
                                tone="primary"
                            >
                                {summaryText}
                            </AppText>
                        ) : null}
                        {attachments.length === 0 ? (
                            <AppText
                                testID="details-attachments-empty"
                                variant="bodyMd"
                                tone="secondary"
                            >
                                {translate("conversation.attachmentsEmpty")}
                            </AppText>
                        ) : (
                            <View testID="details-attachments-list" style={{ gap: spacing.xs }}>
                                {attachments.map((attachment, index) => (
                                    <DetailsAttachmentRow
                                        key={`${attachment.id}-${index}`}
                                        orgId={orgId}
                                        conversationId={conversationId}
                                        attachment={attachment}
                                    />
                                ))}
                            </View>
                        )}
                    </>
                )}
            </Surface>
        </View>
    );
}
