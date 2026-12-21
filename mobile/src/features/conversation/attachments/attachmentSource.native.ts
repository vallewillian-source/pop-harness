import { useCallback, useMemo, useState } from "react";
import { getToken } from "@console/api/client";
import { attachmentPath } from "@console/api/conversation";
import { platform } from "@console/platform";
import type {
    AttachmentDownloadInput,
    AttachmentSourceOptions,
    AttachmentSourceState,
} from "./types";

const noopTarget = (_node: unknown): void => undefined;

export function useAttachmentSource({
    orgId,
    conversationId,
    attachmentId,
    enabled = true,
}: AttachmentSourceOptions): AttachmentSourceState {
    const [generation, setGeneration] = useState(0);
    const ready = enabled && attachmentId !== "";
    const token = getToken();
    const resource = useMemo(() => {
        if (!ready) return { url: null, headers: undefined };
        const url = `${platform().apiBase}${attachmentPath(orgId, conversationId, attachmentId)}`;
        const headers: Record<string, string> | undefined =
            token === null ? undefined : { authorization: `Bearer ${token}` };
        return { url, headers };
    }, [ready, orgId, conversationId, attachmentId, token, generation]);
    const retry = useCallback(() => {
        setGeneration((value) => value + 1);
    }, []);
    const ensure = useCallback((): Promise<Blob> => {
        if (!ready || resource.url === null) {
            return Promise.reject(new Error("attachment is unavailable"));
        }
        return Promise.reject(new Error("attachment download is unavailable"));
    }, [ready, resource.url, generation]);

    return {
        status: ready && resource.url !== null ? "ready" : "error",
        url: resource.url,
        headers: resource.headers,
        blob: null,
        targetRef: noopTarget,
        retry,
        ensure,
    };
}

export async function downloadAttachmentSource(input: AttachmentDownloadInput): Promise<void> {
    const url =
        input.source.url ??
        `${platform().apiBase}${attachmentPath(input.orgId, input.conversationId, input.attachmentId)}`;
    platform().download(url, input.name);
}
