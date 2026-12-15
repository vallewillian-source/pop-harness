import { getToken, requestBytes, type BinaryRequestOptions, type BinaryResponse } from "./client";
import { attachmentPath, type ConversationAttachment, type SentMessage } from "./conversation";
import type { InternalMessage } from "./internalChat";

export const MAX_FILES_PER_SEND = 10;
export const CAPTION_MAX_CHARS = 1024;
export const DEFAULT_MAX_FILE_BYTES = 20_971_520;

export const ACCEPTED_FILE_MIME_TYPES = [
    "image/jpeg",
    "image/png",
    "image/webp",
    "image/gif",
    "application/pdf",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    "application/vnd.ms-excel",
] as const;

export const ACCEPTED_FILE_EXTENSIONS = [
    "jpg",
    "jpeg",
    "png",
    "webp",
    "gif",
    "pdf",
    "docx",
    "xlsx",
    "pptx",
    "xls",
] as const;

export const ACCEPTED_FILE_ACCEPT = [
    ...ACCEPTED_FILE_MIME_TYPES,
    ...ACCEPTED_FILE_EXTENSIONS.map((extension) => `.${extension}`),
].join(",");

const IMAGE_MIME_TYPES = new Set([
    "image/jpeg",
    "image/png",
    "image/webp",
    "image/gif",
]);

const IMAGE_EXTENSIONS = new Set(["jpg", "jpeg", "png", "webp", "gif"]);

const ACCEPTED_MIME_SET = new Set<string>(ACCEPTED_FILE_MIME_TYPES);
const ACCEPTED_EXTENSION_SET = new Set<string>(ACCEPTED_FILE_EXTENSIONS);

export type ConversationFileErrorCode =
    | "file_too_large"
    | "file_type_not_accepted"
    | "storage_unavailable"
    | "idempotency_conflict"
    | "conversation_closed"
    | "files_not_supported"
    | "forbidden"
    | "not_found"
    | "unauthorized"
    | "network"
    | "invalid"
    | "aborted"
    | "unknown";

export class ConversationFileError extends Error {
    readonly status: number;
    readonly code: ConversationFileErrorCode;
    readonly details: unknown;

    constructor(
        status: number,
        code: ConversationFileErrorCode,
        message: string,
        details: unknown = null,
    ) {
        super(message);
        this.name = "ConversationFileError";
        this.status = status;
        this.code = code;
        this.details = details;
    }
}

export function isAbortError(error: unknown): boolean {
    if (error instanceof ConversationFileError) return error.code === "aborted";
    return (
        typeof error === "object" &&
        error !== null &&
        "name" in error &&
        (error as { name?: unknown }).name === "AbortError"
    );
}

export function fileExtension(name: string): string {
    const base = name.split(/[/\\]/).pop() ?? name;
    const dot = base.lastIndexOf(".");
    if (dot <= 0 || dot === base.length - 1) return "";
    return base.slice(dot + 1).toLowerCase();
}

function normalizedMime(type: string | null | undefined): string {
    return (type ?? "").split(";")[0]?.trim().toLowerCase() ?? "";
}

export function isAcceptedFileType(file: { name: string; type?: string | null }): boolean {
    const mime = normalizedMime(file.type);
    const extension = fileExtension(file.name);
    if (mime !== "" && mime !== "application/octet-stream") {
        if (!ACCEPTED_MIME_SET.has(mime)) return false;
        if (extension !== "" && !ACCEPTED_EXTENSION_SET.has(extension)) return false;
        return true;
    }
    return ACCEPTED_EXTENSION_SET.has(extension);
}

export function isImageMime(mime: string | null | undefined): boolean {
    return IMAGE_MIME_TYPES.has(normalizedMime(mime));
}

export function isImageAttachment(
    attachment: Pick<ConversationAttachment, "mime"> & { name?: string | null },
): boolean {
    const mime = normalizedMime(attachment.mime);
    if (mime !== "") return IMAGE_MIME_TYPES.has(mime);
    return IMAGE_EXTENSIONS.has(fileExtension(attachment.name ?? ""));
}

function trimNumber(value: number): string {
    const rounded = Math.round(value * 100) / 100;
    return String(rounded);
}

export function formatFileSize(bytes: number | null | undefined): string {
    if (bytes === null || bytes === undefined || !Number.isFinite(bytes) || bytes <= 0) return "";
    if (bytes < 1024) return `${Math.round(bytes)} B`;
    if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
    if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
    return `${(bytes / (1024 * 1024 * 1024)).toFixed(1)} GB`;
}

export function formatFileLimit(bytes: number): string {
    if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
    if (bytes >= 1024 * 1024) return `${trimNumber(bytes / (1024 * 1024))} MB`;
    if (bytes >= 1024) return `${trimNumber(bytes / 1024)} KB`;
    return `${Math.round(bytes)} B`;
}

export function conversationFilesPath(orgId: string, conversationId: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(orgId)}/conversations/${encodeURIComponent(
        conversationId,
    )}/files`;
}

export function internalConversationFilesPath(orgId: string, conversationId: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(
        orgId,
    )}/internal-conversations/${encodeURIComponent(conversationId)}/files`;
}

export type UploadProgressHandler = (percent: number) => void;

export type UploadFileInput = {
    orgId: string;
    conversationId: string;
    file: File;
    clientMessageId: string;
    caption?: string;
    ifMatch?: number;
    onProgress?: UploadProgressHandler;
    signal?: AbortSignal;
};

type ErrorBody = {
    code?: unknown;
    message?: unknown;
    details?: unknown;
};

function errorCode(status: number, body: ErrorBody | null): ConversationFileErrorCode {
    const serverCode = typeof body?.code === "string" ? body.code : "";
    if (serverCode === "file_too_large" || status === 413) return "file_too_large";
    if (serverCode === "file_type_not_accepted" || status === 415) {
        return "file_type_not_accepted";
    }
    if (serverCode === "storage_unavailable" || status === 503) return "storage_unavailable";
    if (serverCode === "idempotency_conflict") return "idempotency_conflict";
    if (serverCode === "conversation_closed") return "conversation_closed";
    if (serverCode === "files_not_supported") return "files_not_supported";
    if (status === 401) return "unauthorized";
    if (status === 403) return "forbidden";
    if (status === 404) return "not_found";
    if (status === 400) return "invalid";
    if (status === 409) return "idempotency_conflict";
    return "unknown";
}

function parseBody(text: string): unknown {
    if (!text) return undefined;
    try {
        return JSON.parse(text) as unknown;
    } catch {
        return undefined;
    }
}

function responseError(status: number, text: string): ConversationFileError {
    const parsed = parseBody(text);
    const body =
        typeof parsed === "object" && parsed !== null ? (parsed as ErrorBody) : null;
    const code = errorCode(status, body);
    const message =
        typeof body?.message === "string" && body.message !== ""
            ? body.message
            : `HTTP ${status}`;
    return new ConversationFileError(status, code, message, body?.details ?? null);
}

function abortedError(): ConversationFileError {
    return new ConversationFileError(0, "aborted", "upload aborted");
}

function uploadMultipart<T>(
    path: string,
    input: UploadFileInput,
    extraHeaders: Record<string, string> = {},
): Promise<T> {
    return new Promise<T>((resolve, reject) => {
        if (input.signal?.aborted === true) {
            reject(abortedError());
            return;
        }
        const xhr = new XMLHttpRequest();
        const cleanup = () => {
            input.signal?.removeEventListener("abort", onAbort);
        };
        const onAbort = () => {
            xhr.abort();
        };
        xhr.open("POST", path, true);
        const token = getToken();
        if (token !== null) xhr.setRequestHeader("Authorization", `Bearer ${token}`);
        xhr.setRequestHeader("Accept", "application/json");
        for (const [name, value] of Object.entries(extraHeaders)) {
            xhr.setRequestHeader(name, value);
        }
        const totalBytes = input.file.size;
        xhr.upload.onprogress = (event) => {
            const total =
                event.lengthComputable && event.total > 0 ? event.total : totalBytes;
            if (total <= 0) {
                input.onProgress?.(0);
                return;
            }
            const percent = Math.min(
                100,
                Math.max(0, Math.round((event.loaded / total) * 100)),
            );
            input.onProgress?.(percent);
        };
        xhr.onload = () => {
            cleanup();
            if (xhr.status >= 200 && xhr.status < 300) {
                resolve(parseBody(xhr.responseText) as T);
                return;
            }
            reject(responseError(xhr.status, xhr.responseText));
        };
        xhr.onerror = () => {
            cleanup();
            reject(new ConversationFileError(0, "network", "network error"));
        };
        xhr.onabort = () => {
            cleanup();
            reject(abortedError());
        };
        xhr.ontimeout = () => {
            cleanup();
            reject(new ConversationFileError(0, "network", "request timed out"));
        };
        if (input.signal !== undefined) {
            input.signal.addEventListener("abort", onAbort, { once: true });
        }
        const form = new FormData();
        form.append("file", input.file);
        form.append("client_message_id", input.clientMessageId);
        if (input.caption !== undefined && input.caption !== "") {
            form.append("caption", input.caption);
        }
        xhr.send(form);
    });
}

export function uploadConversationFile(input: UploadFileInput): Promise<SentMessage> {
    const headers: Record<string, string> =
        input.ifMatch === undefined ? {} : { "If-Match": String(input.ifMatch) };
    return uploadMultipart<SentMessage>(
        conversationFilesPath(input.orgId, input.conversationId),
        input,
        headers,
    );
}

export function uploadInternalConversationFile(
    input: Omit<UploadFileInput, "ifMatch">,
): Promise<InternalMessage> {
    return uploadMultipart<InternalMessage>(
        internalConversationFilesPath(input.orgId, input.conversationId),
        input,
    );
}

export function fetchAttachment(
    orgId: string,
    conversationId: string,
    attachmentId: string,
    options: BinaryRequestOptions = {},
): Promise<BinaryResponse> {
    return requestBytes(attachmentPath(orgId, conversationId, attachmentId), options);
}

export function triggerBlobDownload(url: string, name: string): void {
    const anchor = document.createElement("a");
    anchor.href = url;
    anchor.download = name;
    anchor.rel = "noopener";
    anchor.style.display = "none";
    document.body.appendChild(anchor);
    try {
        anchor.click();
    } finally {
        anchor.remove();
    }
}

export function revokeBlobUrlSoon(url: string): void {
    globalThis.setTimeout(() => {
        try {
            URL.revokeObjectURL(url);
        } catch {
            return;
        }
    }, 0);
}

export async function downloadAttachment(
    orgId: string,
    conversationId: string,
    attachmentId: string,
    name: string,
): Promise<void> {
    const response = await fetchAttachment(orgId, conversationId, attachmentId);
    if (response.status !== 200) {
        throw new ConversationFileError(response.status, "unknown", `HTTP ${response.status}`);
    }
    const url = URL.createObjectURL(response.blob);
    try {
        triggerBlobDownload(url, name);
    } finally {
        revokeBlobUrlSoon(url);
    }
}
