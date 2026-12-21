import { useCallback } from "react";
import { downloadAttachment, triggerBlobDownload } from "@console/api/conversationFiles";
import { useAttachmentSource as useConsoleAttachmentSource } from "@console/hooks/useAttachmentSource";
import type {
    AttachmentDownloadInput,
    AttachmentSourceOptions,
    AttachmentSourceState,
} from "./types";

export function useAttachmentSource(options: AttachmentSourceOptions): AttachmentSourceState {
    const source = useConsoleAttachmentSource(options);
    const targetRef = useCallback(
        (node: unknown) => {
            source.targetRef(node as HTMLElement | null);
        },
        [source.targetRef],
    );
    return {
        status: source.status,
        url: source.url,
        blob: source.blob,
        targetRef,
        retry: source.retry,
        ensure: source.ensure,
    };
}

export async function downloadAttachmentSource(input: AttachmentDownloadInput): Promise<void> {
    if (input.source.status === "ready" && input.source.url !== null) {
        triggerBlobDownload(input.source.url, input.name);
        return;
    }
    await downloadAttachment(input.orgId, input.conversationId, input.attachmentId, input.name);
}
