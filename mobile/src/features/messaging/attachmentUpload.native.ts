import { getToken } from "@console/api/client";
import type { SentMessage } from "@console/api/conversation";
import {
    ConversationFileError,
    conversationFilesPath,
    internalConversationFilesPath,
    type ConversationFileErrorCode,
} from "@console/api/conversationFiles";
import type { InternalMessage } from "@console/api/internalChat";
import { platform } from "@console/platform";
import type {
    ConversationUploadInput,
    InternalUploadInput,
    PickedAttachment,
} from "./AttachmentTray";

type ErrorBody = {
    code?: unknown;
    message?: unknown;
    details?: unknown;
};

type NativeUploadOptions = {
    path: string;
    file: PickedAttachment;
    clientMessageId: string;
    caption?: string;
    replyToMessageId?: string | null;
    ifMatch?: number;
    onProgress?: (percent: number) => void;
    signal?: AbortSignal;
};

function parseBody(text: string): unknown {
    if (!text) return undefined;
    try {
        return JSON.parse(text) as unknown;
    } catch {
        return undefined;
    }
}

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

function uploadNative<T>(options: NativeUploadOptions): Promise<T> {
    return new Promise<T>((resolve, reject) => {
        if (options.signal?.aborted === true) {
            reject(abortedError());
            return;
        }
        const xhr = new XMLHttpRequest();
        const cleanup = () => {
            options.signal?.removeEventListener("abort", onAbort);
        };
        const onAbort = () => {
            xhr.abort();
        };
        const networkError = (message: string) => {
            cleanup();
            reject(new ConversationFileError(0, "network", message));
        };
        xhr.open("POST", `${platform().apiBase}${options.path}`, true);
        const token = getToken();
        if (token !== null) xhr.setRequestHeader("Authorization", `Bearer ${token}`);
        xhr.setRequestHeader("Accept", "application/json");
        if (options.ifMatch !== undefined) {
            xhr.setRequestHeader("If-Match", String(options.ifMatch));
        }
        const totalBytes = options.file.size;
        if (xhr.upload !== undefined && xhr.upload !== null) {
            xhr.upload.onprogress = (event) => {
                const total =
                    event.lengthComputable && event.total > 0 ? event.total : totalBytes;
                if (total <= 0) {
                    options.onProgress?.(0);
                    return;
                }
                const percent = Math.min(
                    100,
                    Math.max(0, Math.round((event.loaded / total) * 100)),
                );
                options.onProgress?.(percent);
            };
        }
        xhr.onload = () => {
            cleanup();
            if (xhr.status >= 200 && xhr.status < 300) {
                resolve(parseBody(xhr.responseText) as T);
                return;
            }
            reject(responseError(xhr.status, xhr.responseText));
        };
        xhr.onerror = () => networkError("network error");
        xhr.onabort = () => {
            cleanup();
            reject(abortedError());
        };
        xhr.ontimeout = () => networkError("request timed out");
        if (options.signal !== undefined) {
            options.signal.addEventListener("abort", onAbort, { once: true });
        }
        const form = new FormData();
        form.append(
            "file",
            {
                uri: options.file.uri,
                name: options.file.name,
                type: options.file.mime === "" ? "application/octet-stream" : options.file.mime,
            } as unknown as Blob,
        );
        form.append("client_message_id", options.clientMessageId);
        if (options.caption !== undefined && options.caption !== "") {
            form.append("caption", options.caption);
        }
        if (
            options.replyToMessageId !== undefined &&
            options.replyToMessageId !== null &&
            options.replyToMessageId !== ""
        ) {
            form.append("reply_to_message_id", options.replyToMessageId);
        }
        xhr.send(form);
    });
}

export function uploadConversationAttachment(
    input: ConversationUploadInput,
): Promise<SentMessage> {
    return uploadNative<SentMessage>({
        path: conversationFilesPath(input.orgId, input.conversationId),
        file: input.file,
        clientMessageId: input.clientMessageId,
        caption: input.caption,
        replyToMessageId: input.replyToMessageId,
        ifMatch: input.ifMatch,
        onProgress: input.onProgress,
        signal: input.signal,
    });
}

export function uploadInternalAttachment(input: InternalUploadInput): Promise<InternalMessage> {
    return uploadNative<InternalMessage>({
        path: internalConversationFilesPath(input.orgId, input.conversationId),
        file: input.file,
        clientMessageId: input.clientMessageId,
        caption: input.caption,
        onProgress: input.onProgress,
        signal: input.signal,
    });
}

export type { ConversationUploadInput, InternalUploadInput, PickedAttachment };
