import { getToken } from "@console/api/client";
import type { SentMessage } from "@console/api/conversation";
import {
    ConversationFileError,
    conversationFilesPath,
    uploadInternalConversationFile,
    type ConversationFileErrorCode,
} from "@console/api/conversationFiles";
import type { InternalMessage } from "@console/api/internalChat";
import type {
    ConversationUploadInput,
    InternalUploadInput,
    PickedAttachment,
} from "./AttachmentTray";

function webFile(file: PickedAttachment): File {
    if (file.file === undefined) {
        throw new ConversationFileError(0, "invalid", "selected file has no content");
    }
    return file.file;
}

type ErrorBody = {
    code?: unknown;
    message?: unknown;
    details?: unknown;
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
    if (serverCode === "send_not_confirmed") return "send_not_confirmed";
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

function uploadConversationWithReply(input: ConversationUploadInput): Promise<SentMessage> {
    return new Promise<SentMessage>((resolve, reject) => {
        if (input.signal?.aborted === true) {
            reject(new ConversationFileError(0, "aborted", "upload aborted"));
            return;
        }
        const xhr = new XMLHttpRequest();
        const cleanup = () => {
            input.signal?.removeEventListener("abort", onAbort);
        };
        const onAbort = () => {
            xhr.abort();
        };
        xhr.open("POST", conversationFilesPath(input.orgId, input.conversationId), true);
        const token = getToken();
        if (token !== null) xhr.setRequestHeader("Authorization", `Bearer ${token}`);
        xhr.setRequestHeader("Accept", "application/json");
        if (input.ifMatch !== undefined) {
            xhr.setRequestHeader("If-Match", String(input.ifMatch));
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
                resolve(parseBody(xhr.responseText) as SentMessage);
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
            reject(new ConversationFileError(0, "aborted", "upload aborted"));
        };
        xhr.ontimeout = () => {
            cleanup();
            reject(new ConversationFileError(0, "send_not_confirmed", "send not confirmed"));
        };
        if (input.signal !== undefined) {
            input.signal.addEventListener("abort", onAbort, { once: true });
        }
        const form = new FormData();
        form.append("file", webFile(input.file));
        form.append("client_message_id", input.clientMessageId);
        if (input.caption !== undefined && input.caption !== "") {
            form.append("caption", input.caption);
        }
        if (
            input.replyToMessageId !== undefined &&
            input.replyToMessageId !== null &&
            input.replyToMessageId !== ""
        ) {
            form.append("reply_to_message_id", input.replyToMessageId);
        }
        xhr.send(form);
    });
}

export function uploadConversationAttachment(
    input: ConversationUploadInput,
): Promise<SentMessage> {
    return uploadConversationWithReply(input);
}

export function uploadInternalAttachment(input: InternalUploadInput): Promise<InternalMessage> {
    return uploadInternalConversationFile({
        orgId: input.orgId,
        conversationId: input.conversationId,
        file: webFile(input.file),
        clientMessageId: input.clientMessageId,
        caption: input.caption,
        ...(input.replyToMessageId === undefined ||
        input.replyToMessageId === null ||
        input.replyToMessageId === ""
            ? {}
            : { replyToMessageId: input.replyToMessageId }),
        onProgress: input.onProgress,
        signal: input.signal,
    });
}

export type { ConversationUploadInput, InternalUploadInput, PickedAttachment };
