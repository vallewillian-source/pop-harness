export type AttachmentSourceStatus = "idle" | "loading" | "ready" | "error";

export type AttachmentSourceOptions = {
    orgId: string;
    conversationId: string;
    attachmentId: string;
    enabled?: boolean;
};

export type AttachmentSourceState = {
    status: AttachmentSourceStatus;
    url: string | null;
    headers?: Record<string, string>;
    blob: Blob | null;
    targetRef: (node: unknown) => void;
    retry: () => void;
    ensure: () => Promise<Blob>;
};

export type AttachmentDownloadInput = {
    orgId: string;
    conversationId: string;
    attachmentId: string;
    name: string;
    source: Pick<AttachmentSourceState, "status" | "url">;
};
