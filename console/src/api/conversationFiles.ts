import { getToken, requestBytes, type BinaryRequestOptions, type BinaryResponse } from "./client";
import { attachmentPath, type ConversationAttachment, type SentMessage } from "./conversation";
import type { InternalMessage } from "./internalChat";
import { platform } from "../platform";

export const MAX_FILES_PER_SEND = 10;
export const CAPTION_MAX_CHARS = 1024;
export const DEFAULT_MAX_FILE_BYTES = 104_857_600;

export function resolveMaxFileBytes(serverBytes: number | null | undefined): number {
    if (
        serverBytes !== null &&
        serverBytes !== undefined &&
        Number.isFinite(serverBytes) &&
        serverBytes > 0
    ) {
        return Math.trunc(serverBytes);
    }
    return DEFAULT_MAX_FILE_BYTES;
}

export type OutboundFamily = "image" | "document" | "audio" | "video";

export type OutboundFileType = {
    mime: string;
    extensions: readonly string[];
    family: OutboundFamily;
    playableAudio?: boolean;
};

const OPENXML_MIME_PREFIX = "application/vnd.openxmlformats-officedocument";

export const OUTBOUND_FILE_TYPES: readonly OutboundFileType[] = [
    { mime: "image/jpeg", extensions: ["jpg", "jpeg"], family: "image" },
    { mime: "image/png", extensions: ["png"], family: "image" },
    { mime: "image/webp", extensions: ["webp"], family: "image" },
    { mime: "image/gif", extensions: ["gif"], family: "image" },
    { mime: "application/pdf", extensions: ["pdf"], family: "document" },
    {
        mime: `${OPENXML_MIME_PREFIX}.wordprocessingml.document`,
        extensions: ["docx"],
        family: "document",
    },
    {
        mime: `${OPENXML_MIME_PREFIX}.spreadsheetml.sheet`,
        extensions: ["xlsx"],
        family: "document",
    },
    {
        mime: `${OPENXML_MIME_PREFIX}.presentationml.presentation`,
        extensions: ["pptx"],
        family: "document",
    },
    { mime: "application/vnd.ms-excel", extensions: ["xls"], family: "document" },
    { mime: "application/msword", extensions: ["doc"], family: "document" },
    { mime: "application/vnd.ms-powerpoint", extensions: ["ppt"], family: "document" },
    {
        mime: "application/vnd.oasis.opendocument.text",
        extensions: ["odt"],
        family: "document",
    },
    {
        mime: "application/vnd.oasis.opendocument.spreadsheet",
        extensions: ["ods"],
        family: "document",
    },
    {
        mime: "application/vnd.oasis.opendocument.presentation",
        extensions: ["odp"],
        family: "document",
    },
    { mime: "text/plain", extensions: ["txt", "log"], family: "document" },
    { mime: "text/markdown", extensions: ["md"], family: "document" },
    { mime: "text/csv", extensions: ["csv"], family: "document" },
    { mime: "text/tab-separated-values", extensions: ["tsv"], family: "document" },
    { mime: "application/json", extensions: ["json"], family: "document" },
    { mime: "text/xml", extensions: ["xml"], family: "document" },
    { mime: "application/xml", extensions: ["xml"], family: "document" },
    { mime: "application/yaml", extensions: ["yaml", "yml"], family: "document" },
    { mime: "text/calendar", extensions: ["ics"], family: "document" },
    { mime: "text/vcard", extensions: ["vcf"], family: "document" },
    { mime: "text/html", extensions: ["html", "htm"], family: "document" },
    { mime: "application/rtf", extensions: ["rtf"], family: "document" },
    { mime: "audio/mpeg", extensions: ["mp3"], family: "audio", playableAudio: true },
    { mime: "audio/m4a", extensions: ["m4a"], family: "audio", playableAudio: true },
    { mime: "audio/ogg", extensions: ["ogg", "oga"], family: "audio", playableAudio: true },
    { mime: "audio/opus", extensions: ["opus"], family: "audio", playableAudio: true },
    { mime: "audio/x-wav", extensions: ["wav"], family: "document" },
    { mime: "audio/amr", extensions: ["amr"], family: "audio", playableAudio: true },
    { mime: "audio/aac", extensions: ["aac"], family: "audio", playableAudio: true },
    { mime: "audio/x-flac", extensions: ["flac"], family: "document" },
    { mime: "audio/x-aiff", extensions: ["aiff", "aif"], family: "document" },
    { mime: "video/mp4", extensions: ["mp4"], family: "video" },
    { mime: "video/x-m4v", extensions: ["m4v"], family: "video" },
    { mime: "video/quicktime", extensions: ["mov"], family: "video" },
    { mime: "video/webm", extensions: ["webm"], family: "video" },
    { mime: "video/x-matroska", extensions: ["mkv"], family: "video" },
    { mime: "video/x-msvideo", extensions: ["avi"], family: "video" },
    { mime: "video/mpeg", extensions: ["mpg", "mpeg"], family: "video" },
    { mime: "video/x-ms-wmv", extensions: ["wmv"], family: "video" },
    { mime: "video/x-flv", extensions: ["flv"], family: "video" },
];

export const BLOCKED_FILE_EXTENSIONS: readonly string[] = [
    "exe",
    "dll",
    "so",
    "com",
    "scr",
    "msi",
    "bat",
    "cmd",
    "ps1",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "sh",
    "bash",
    "py",
    "pl",
    "rb",
    "php",
    "jar",
    "apk",
    "app",
    "deb",
    "rpm",
    "dmg",
    "elf",
    "svg",
];

const BLOCKED_EXTENSION_SET = new Set<string>(BLOCKED_FILE_EXTENSIONS);

export const ACCEPTED_FILE_MIME_TYPES: readonly string[] = OUTBOUND_FILE_TYPES.map(
    (entry) => entry.mime,
);

export const ACCEPTED_FILE_EXTENSIONS: readonly string[] = [
    ...new Set(OUTBOUND_FILE_TYPES.flatMap((entry) => entry.extensions)),
];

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
    | "reply_target_not_found"
    | "network"
    | "send_not_confirmed"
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

export function isBlockedFileExtension(extension: string): boolean {
    return BLOCKED_EXTENSION_SET.has(extension.trim().replace(/^\./, "").toLowerCase());
}

export function outboundTypeOf(file: { name: string; type?: string | null }): OutboundFileType | null {
    const mime = normalizedMime(file.type);
    if (mime !== "" && mime !== "application/octet-stream") {
        return OUTBOUND_FILE_TYPES.find((entry) => entry.mime === mime) ?? null;
    }
    const extension = fileExtension(file.name);
    return OUTBOUND_FILE_TYPES.find((entry) => entry.extensions.includes(extension)) ?? null;
}

export function outboundFamilyOf(file: { name: string; type?: string | null }): OutboundFamily | null {
    return outboundTypeOf(file)?.family ?? null;
}

export function isPlayableAudioFile(file: { name: string; type?: string | null }): boolean {
    return outboundTypeOf(file)?.playableAudio === true;
}

export function isAcceptedFileType(file: { name: string; type?: string | null }): boolean {
    const mime = normalizedMime(file.type);
    const extension = fileExtension(file.name);
    if (BLOCKED_EXTENSION_SET.has(extension)) return false;
    if (mime !== "" && mime !== "application/octet-stream") {
        const byMime = OUTBOUND_FILE_TYPES.find((entry) => entry.mime === mime);
        if (byMime === undefined) return false;
        if (extension !== "") {
            if (!ACCEPTED_EXTENSION_SET.has(extension)) return false;
            if (byMime.extensions.includes(extension)) return true;
            const byExtension = OUTBOUND_FILE_TYPES.find((entry) =>
                entry.extensions.includes(extension),
            );
            if (byExtension === undefined) return false;
            const audioVideoPair =
                (byMime.family === "audio" && byExtension.family === "video") ||
                (byMime.family === "video" && byExtension.family === "audio");
            return audioVideoPair || byMime.family === byExtension.family && byMime.family === "audio";
        }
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
    replyToMessageId?: string;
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
    if (serverCode === "send_not_confirmed") return "send_not_confirmed";
    if (serverCode === "idempotency_conflict") return "idempotency_conflict";
    if (serverCode === "reply_target_not_found") return "reply_target_not_found";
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
            reject(new ConversationFileError(0, "send_not_confirmed", "send not confirmed"));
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
        if (input.replyToMessageId !== undefined && input.replyToMessageId !== "") {
            form.append("reply_to_message_id", input.replyToMessageId);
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
    platform().download(url, name);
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
