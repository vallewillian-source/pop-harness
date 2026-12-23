import { useState } from "react";
import { SofaButton, SofaIcon } from "@sofacoding/sofa-ui";
import type { ConversationAttachment } from "../../api/conversation";
import { downloadAttachment, formatFileSize } from "../../api/conversationFiles";
import { useI18n } from "../../i18n";
import {
    dangerousFileWarning,
    mediaReasonLabel,
    mediaStateLabel,
} from "../../media/mediaText";

export type AttachmentStateCardKind = "pending" | "failed" | "dangerous";

export type AttachmentStateCardProps = {
    kind: AttachmentStateCardKind;
    attachment: ConversationAttachment;
    orgId: string;
    conversationId: string;
};

function IconWarning({ size = 15 }: { size?: number }) {
    return (
        <SofaIcon size={size} aria-hidden="true">
            <path d="M12 3 2.6 19.2a1 1 0 0 0 .86 1.52h17.08a1 1 0 0 0 .86-1.52L12 3Z" />
            <path d="M12 9v4.5" />
            <path d="M12 17h.01" />
        </SofaIcon>
    );
}

function IconDownload({ size = 14 }: { size?: number }) {
    return (
        <SofaIcon size={size} aria-hidden="true">
            <path d="M12 4v11" />
            <path d="m7.5 10.5 4.5 4.5 4.5-4.5" />
            <path d="M5 19.5h14" />
        </SofaIcon>
    );
}

export function AttachmentStateCard({
    kind,
    attachment,
    orgId,
    conversationId,
}: AttachmentStateCardProps) {
    const { translate: t, locale } = useI18n();
    const [downloading, setDownloading] = useState(false);
    const [downloadFailed, setDownloadFailed] = useState(false);
    const name = attachment.name ?? t("conversation.attachmentName");
    const size = formatFileSize(attachment.sizeBytes);
    const validId = attachment.id !== "" && !attachment.id.startsWith("attachment-");

    const download = async () => {
        if (downloading || !validId) return;
        setDownloading(true);
        setDownloadFailed(false);
        try {
            await downloadAttachment(orgId, conversationId, attachment.id, name);
        } catch {
            setDownloadFailed(true);
        } finally {
            setDownloading(false);
        }
    };

    if (kind === "pending") {
        const label = mediaStateLabel("pending", locale);
        return (
            <li
                className="poph-attachment-card poph-attachment-card--pending"
                role="group"
                aria-label={label}
                aria-busy="true"
            >
                <span className="poph-attachment-card__icon poph-attachment-card__icon--pending" aria-hidden="true" />
                <span className="poph-attachment-card__body">
                    <span className="poph-attachment-card__name" title={name}>
                        {name}
                    </span>
                    {size !== "" && <span className="poph-attachment-card__size">{size}</span>}
                    <span className="poph-attachment-card__text" role="status">
                        {label}
                    </span>
                </span>
            </li>
        );
    }

    if (kind === "failed") {
        const label = mediaStateLabel("failed", locale);
        const reason = mediaReasonLabel(attachment.mediaReason, locale);
        return (
            <li
                className="poph-attachment-card poph-attachment-card--failed"
                role="group"
                aria-label={label}
            >
                <span className="poph-attachment-card__icon" aria-hidden="true">
                    <IconWarning />
                </span>
                <span className="poph-attachment-card__body">
                    <span className="poph-attachment-card__name" title={name}>
                        {name}
                    </span>
                    {size !== "" && <span className="poph-attachment-card__size">{size}</span>}
                    <span className="poph-attachment-card__text">{label}</span>
                    {reason !== "" && reason !== label && (
                        <span className="poph-attachment-card__reason">{reason}</span>
                    )}
                </span>
            </li>
        );
    }

    const warning = dangerousFileWarning(locale);
    return (
        <li
            className="poph-attachment-card poph-attachment-card--dangerous"
            role="group"
            aria-label={warning}
        >
            <span className="poph-attachment-card__icon" aria-hidden="true">
                <IconWarning />
            </span>
            <span className="poph-attachment-card__body">
                <span className="poph-attachment-card__name" title={name}>
                    {name}
                </span>
                {size !== "" && <span className="poph-attachment-card__size">{size}</span>}
                <span className="poph-attachment-card__text">{warning}</span>
                <span className="poph-attachment-card__reason">
                    {t("conversation.media.dangerous.downloadOnly")}
                </span>
                {downloadFailed && (
                    <span className="poph-attachment-card__reason" role="alert">
                        {t("conversation.files.downloadFailed", { name })}
                    </span>
                )}
            </span>
            <SofaButton
                variant="secondary"
                size="sm"
                className="poph-attachment-card__download"
                icon={<IconDownload />}
                loading={downloading}
                disabled={!validId}
                title={downloading ? t("conversation.files.downloading", { name }) : undefined}
                onClick={() => void download()}
            >
                {t("conversation.downloadAttachment")}
            </SofaButton>
        </li>
    );
}
