import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setToken } from "./client";
import {
    ACCEPTED_FILE_ACCEPT,
    ConversationFileError,
    downloadAttachment,
    fetchAttachment,
    formatFileLimit,
    formatFileSize,
    isAcceptedFileType,
    isBlockedFileExtension,
    isImageAttachment,
    isPlayableAudioFile,
    outboundFamilyOf,
    resolveMaxFileBytes,
    triggerBlobDownload,
    uploadConversationFile,
    uploadInternalConversationFile,
} from "./conversationFiles";
import { FakeServer } from "../testing/server";

class FakeXHR {
    static instances: FakeXHR[] = [];
    method = "";
    url = "";
    async = false;
    headers: Record<string, string> = {};
    body: unknown = null;
    status = 0;
    responseText = "";
    aborted = false;
    upload: { onprogress: ((event: ProgressEvent) => void) | null } = { onprogress: null };
    onload: (() => void) | null = null;
    onerror: (() => void) | null = null;
    onabort: (() => void) | null = null;
    ontimeout: (() => void) | null = null;

    constructor() {
        FakeXHR.instances.push(this);
    }

    open(method: string, url: string, async: boolean): void {
        this.method = method;
        this.url = url;
        this.async = async;
    }

    setRequestHeader(name: string, value: string): void {
        this.headers[name.toLowerCase()] = value;
    }

    send(body: unknown): void {
        this.body = body;
    }

    abort(): void {
        this.aborted = true;
        this.onabort?.();
    }

    emitProgress(loaded: number, total: number, lengthComputable = true): void {
        this.upload.onprogress?.({
            loaded,
            total,
            lengthComputable,
        } as ProgressEvent);
    }

    respond(status: number, body: unknown): void {
        this.status = status;
        this.responseText = typeof body === "string" ? body : JSON.stringify(body);
        this.onload?.();
    }

    fail(): void {
        this.onerror?.();
    }
}

function installXHR(): void {
    FakeXHR.instances = [];
    vi.stubGlobal("XMLHttpRequest", FakeXHR);
}

function uploadFile(): File {
    return new File(["content"], "exam.pdf", { type: "application/pdf" });
}

beforeEach(() => {
    installXHR();
    setToken("poph_test_token");
});

afterEach(() => {
    setToken(null);
    vi.unstubAllGlobals();
});

describe("conversation file uploads", () => {
    it("uploads a WhatsApp file as multipart with bearer, if-match, caption and progress", async () => {
        const progress: number[] = [];
        const pending = uploadConversationFile({
            orgId: "org_1",
            conversationId: "conv_1",
            file: uploadFile(),
            clientMessageId: "cmsg_1",
            caption: "Here is the exam",
            ifMatch: 7,
            onProgress: (percent) => progress.push(percent),
        });
        const xhr = FakeXHR.instances[0];
        expect(xhr).toBeDefined();
        expect(xhr?.method).toBe("POST");
        expect(xhr?.url).toBe("/admin/v1/orgs/org_1/conversations/conv_1/files");
        expect(xhr?.headers["authorization"]).toBe("Bearer poph_test_token");
        expect(xhr?.headers["if-match"]).toBe("7");
        const form = xhr?.body as FormData;
        expect(form.get("client_message_id")).toBe("cmsg_1");
        expect(form.get("caption")).toBe("Here is the exam");
        const file = form.get("file") as File;
        expect(file.name).toBe("exam.pdf");
        expect(file.type).toBe("application/pdf");

        xhr?.emitProgress(25, 100);
        xhr?.emitProgress(100, 100);
        expect(progress).toEqual([25, 100]);

        xhr?.respond(201, {
            message: { id: "msg_1", attachments: [] },
            outbox: { id: "out_1", state: "pending" },
            conversation: { id: "conv_1" },
            transferred: true,
            repeated: false,
        });
        const result = await pending;
        expect(result.message.id).toBe("msg_1");
        expect(result.transferred).toBe(true);
    });

    it("uploads an internal file to the internal route without if-match", async () => {
        const pending = uploadInternalConversationFile({
            orgId: "org_1",
            conversationId: "conv_d",
            file: new File(["sheet"], "sheet.xlsx", {
                type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            }),
            clientMessageId: "cmsg_2",
        });
        const xhr = FakeXHR.instances[0];
        expect(xhr?.url).toBe(
            "/admin/v1/orgs/org_1/internal-conversations/conv_d/files",
        );
        expect(xhr?.headers["if-match"]).toBeUndefined();
        const form = xhr?.body as FormData;
        expect(form.get("caption")).toBeNull();
        xhr?.respond(201, {
            id: "int_1",
            org_id: "org_1",
            conversation_id: "conv_d",
            channel: "internal",
            author_id: "user:me",
            author_name: "Marina",
            text: "",
            attachments: [
                {
                    id: "att_1",
                    name: "sheet.xlsx",
                    mime: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                    size_bytes: 5,
                    url: null,
                },
            ],
            created_at: 1,
        });
        const message = await pending;
        expect(message.attachments?.[0]?.name).toBe("sheet.xlsx");
    });

    it("uploads a WhatsApp file with the reply target in the multipart body", async () => {
        const pending = uploadConversationFile({
            orgId: "org_1",
            conversationId: "conv_1",
            file: uploadFile(),
            clientMessageId: "cmsg_reply",
            caption: "Here is the exam",
            replyToMessageId: "msg_origin",
        });
        const xhr = FakeXHR.instances[0];
        const form = xhr?.body as FormData;
        expect(form.get("reply_to_message_id")).toBe("msg_origin");
        xhr?.respond(201, {
            message: { id: "msg_1", attachments: [] },
            outbox: { id: "out_1", state: "pending" },
            conversation: { id: "conv_1" },
            transferred: true,
            repeated: false,
        });
        await pending;
    });

    it("omits reply_to_message_id when the send has no citation", async () => {
        const pending = uploadConversationFile({
            orgId: "org_1",
            conversationId: "conv_1",
            file: uploadFile(),
            clientMessageId: "cmsg_plain",
        });
        const xhr = FakeXHR.instances[0];
        const form = xhr?.body as FormData;
        expect(form.get("reply_to_message_id")).toBeNull();
        xhr?.respond(201, {
            message: { id: "msg_1", attachments: [] },
            outbox: { id: "out_1", state: "pending" },
            conversation: { id: "conv_1" },
            transferred: true,
            repeated: false,
        });
        await pending;
    });

    it("maps reply_target_not_found to a typed error", async () => {
        const pending = uploadConversationFile({
            orgId: "org_1",
            conversationId: "conv_1",
            file: uploadFile(),
            clientMessageId: "cmsg_gone",
            replyToMessageId: "msg_gone",
        });
        FakeXHR.instances[0]?.respond(404, {
            code: "reply_target_not_found",
            message: "the message to reply to was not found in this conversation",
            details: null,
        });
        await expect(pending).rejects.toMatchObject({
            name: "ConversationFileError",
            status: 404,
            code: "reply_target_not_found",
        });
    });

    it("maps server error codes to typed errors", async () => {
        const cases: Array<{
            status: number;
            body: unknown;
            code: string;
            details?: unknown;
        }> = [
            {
                status: 413,
                body: {
                    code: "file_too_large",
                    message: "too large",
                    details: { limit_bytes: 1024 },
                },
                code: "file_too_large",
                details: { limit_bytes: 1024 },
            },
            {
                status: 415,
                body: { code: "file_type_not_accepted", message: "bad type", details: null },
                code: "file_type_not_accepted",
            },
            {
                status: 503,
                body: { code: "storage_unavailable", message: "store down", details: null },
                code: "storage_unavailable",
            },
            {
                status: 409,
                body: { code: "idempotency_conflict", message: "different content", details: null },
                code: "idempotency_conflict",
            },
            {
                status: 409,
                body: { code: "conversation_closed", message: "closed", details: null },
                code: "conversation_closed",
            },
            {
                status: 401,
                body: { code: "unauthorized", message: "no" },
                code: "unauthorized",
            },
        ];
        for (const entry of cases) {
            installXHR();
            const pending = uploadConversationFile({
                orgId: "org_1",
                conversationId: "conv_1",
                file: uploadFile(),
                clientMessageId: "cmsg_error",
            });
            FakeXHR.instances[0]?.respond(entry.status, entry.body);
            await expect(pending).rejects.toMatchObject({
                name: "ConversationFileError",
                status: entry.status,
                code: entry.code,
            });
            try {
                await pending;
            } catch (error) {
                expect(error).toBeInstanceOf(ConversationFileError);
                if (entry.details !== undefined) {
                    expect((error as ConversationFileError).details).toEqual(entry.details);
                }
            }
        }
    });

    it("maps network failures to a typed error", async () => {
        const pending = uploadConversationFile({
            orgId: "org_1",
            conversationId: "conv_1",
            file: uploadFile(),
            clientMessageId: "cmsg_net",
        });
        FakeXHR.instances[0]?.fail();
        await expect(pending).rejects.toMatchObject({
            code: "network",
            status: 0,
        });
    });

    it("maps a request timeout to send_not_confirmed", async () => {
        const pending = uploadConversationFile({
            orgId: "org_1",
            conversationId: "conv_1",
            file: uploadFile(),
            clientMessageId: "cmsg_timeout",
        });
        FakeXHR.instances[0]?.ontimeout?.();
        await expect(pending).rejects.toMatchObject({
            code: "send_not_confirmed",
            status: 0,
        });
    });

    it("aborts the XHR when the signal aborts and rejects when already aborted", async () => {
        const controller = new AbortController();
        const pending = uploadConversationFile({
            orgId: "org_1",
            conversationId: "conv_1",
            file: uploadFile(),
            clientMessageId: "cmsg_abort",
            signal: controller.signal,
        });
        controller.abort();
        expect(FakeXHR.instances[0]?.aborted).toBe(true);
        await expect(pending).rejects.toMatchObject({ code: "aborted" });

        const preAborted = new AbortController();
        preAborted.abort();
        await expect(
            uploadConversationFile({
                orgId: "org_1",
                conversationId: "conv_1",
                file: uploadFile(),
                clientMessageId: "cmsg_abort_2",
                signal: preAborted.signal,
            }),
        ).rejects.toMatchObject({ code: "aborted" });
    });
});

describe("conversation file helpers", () => {
    it("formats limits and sizes", () => {
        expect(formatFileLimit(20_971_520)).toBe("20 MB");
        expect(formatFileLimit(1)).toBe("1 B");
        expect(formatFileLimit(1024)).toBe("1 KB");
        expect(formatFileLimit(5_242_880)).toBe("5 MB");
        expect(formatFileSize(184_320)).toBe("180 KB");
        expect(formatFileSize(2_097_152)).toBe("2.0 MB");
        expect(formatFileSize(null)).toBe("");
    });

    it("checks the allowlist and image types", () => {
        expect(ACCEPTED_FILE_ACCEPT).toContain("image/jpeg");
        expect(ACCEPTED_FILE_ACCEPT).toContain("application/pdf");
        expect(ACCEPTED_FILE_ACCEPT).toContain(".docx");
        expect(ACCEPTED_FILE_ACCEPT).not.toContain(".exe");
        expect(ACCEPTED_FILE_ACCEPT).toContain("text/plain");
        expect(ACCEPTED_FILE_ACCEPT).toContain("audio/mpeg");
        expect(ACCEPTED_FILE_ACCEPT).toContain(".mp3");
        expect(ACCEPTED_FILE_ACCEPT).toContain(".doc");
        expect(ACCEPTED_FILE_ACCEPT).toContain(".ppt");
        expect(isAcceptedFileType({ name: "exam.pdf", type: "application/pdf" })).toBe(true);
        expect(isAcceptedFileType({ name: "photo.JPG", type: "image/jpeg" })).toBe(true);
        expect(isAcceptedFileType({ name: "sheet.xlsx", type: "" })).toBe(true);
        expect(
            isAcceptedFileType({
                name: "sheet.xlsx",
                type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            }),
        ).toBe(true);
        expect(isAcceptedFileType({ name: "notes.txt", type: "text/plain" })).toBe(true);
        expect(isAcceptedFileType({ name: "voice.mp3", type: "audio/mpeg" })).toBe(true);
        expect(isAcceptedFileType({ name: "voice.ogg", type: "audio/ogg" })).toBe(true);
        expect(isAcceptedFileType({ name: "call.wav", type: "audio/x-wav" })).toBe(true);
        expect(isAcceptedFileType({ name: "legacy.doc", type: "application/msword" })).toBe(true);
        expect(isAcceptedFileType({ name: "slides.ppt", type: "application/vnd.ms-powerpoint" })).toBe(true);
        expect(isAcceptedFileType({ name: "script.sh", type: "text/plain" })).toBe(false);
        expect(isAcceptedFileType({ name: "photo.png", type: "text/x-shellscript" })).toBe(false);
        expect(isAcceptedFileType({ name: "archive.zip", type: "application/zip" })).toBe(false);
        expect(isAcceptedFileType({ name: "program.exe", type: "application/x-msdownload" })).toBe(
            false,
        );
        expect(isAcceptedFileType({ name: "exam.pdf", type: "text/plain" })).toBe(false);
        expect(isImageAttachment({ mime: "image/png", name: "a.png" })).toBe(true);
        expect(isImageAttachment({ mime: "image/webp", name: "a.webp" })).toBe(true);
        expect(isImageAttachment({ mime: "image/gif", name: "a.gif" })).toBe(true);
        expect(isImageAttachment({ mime: "image/jpeg", name: "a.jpg" })).toBe(true);
        expect(isImageAttachment({ mime: "application/pdf", name: "a.pdf" })).toBe(false);
        expect(isImageAttachment({ mime: null, name: "a.png" })).toBe(true);
    });

    it("resolves the file limit from the server value or the 100 MB default", () => {
        expect(resolveMaxFileBytes(20971520)).toBe(20971520);
        expect(resolveMaxFileBytes(104857600.9)).toBe(104857600);
        expect(resolveMaxFileBytes(null)).toBe(104857600);
        expect(resolveMaxFileBytes(undefined)).toBe(104857600);
        expect(resolveMaxFileBytes(0)).toBe(104857600);
        expect(resolveMaxFileBytes(-5)).toBe(104857600);
        expect(resolveMaxFileBytes(0 / 0)).toBe(104857600);
    });

    it("classifies outbound families and playable audio", () => {
        expect(outboundFamilyOf({ name: "voice.mp3", type: "audio/mpeg" })).toBe("audio");
        expect(outboundFamilyOf({ name: "call.wav", type: "audio/x-wav" })).toBe("document");
        expect(outboundFamilyOf({ name: "clip.mp4", type: "video/mp4" })).toBe("video");
        expect(outboundFamilyOf({ name: "photo.png", type: "image/png" })).toBe("image");
        expect(outboundFamilyOf({ name: "notes.md", type: "" })).toBe("document");
        expect(outboundFamilyOf({ name: "archive.zip", type: "application/zip" })).toBeNull();
        expect(isPlayableAudioFile({ name: "voice.ogg", type: "audio/ogg" })).toBe(true);
        expect(isPlayableAudioFile({ name: "voice.opus", type: "" })).toBe(true);
        expect(isPlayableAudioFile({ name: "call.wav", type: "audio/x-wav" })).toBe(false);
        expect(isBlockedFileExtension("exe")).toBe(true);
        expect(isBlockedFileExtension(".SH")).toBe(true);
        expect(isBlockedFileExtension("pdf")).toBe(false);
    });

    it("fetches attachment bytes with the bearer token", async () => {
        const server = new FakeServer()
            .respond("GET", "/conversations/conv_1/attachments/att_1", {
                status: 200,
                text: "bytes",
                headers: { "content-type": "application/pdf" },
            })
            .install();
        const response = await fetchAttachment("org_1", "conv_1", "att_1");
        expect(response.status).toBe(200);
        expect(response.blob).toBeInstanceOf(Blob);
        expect(response.blob.size).toBe("bytes".length);
        const calls = server.callsFor("GET", "/conversations/conv_1/attachments/att_1");
        expect(calls).toHaveLength(1);
        expect(calls[0]?.headers["authorization"]).toBe("Bearer poph_test_token");
        expect(calls[0]?.url).toBe(
            "/admin/v1/orgs/org_1/conversations/conv_1/attachments/att_1",
        );
        expect(calls[0]?.url).not.toMatch(/whatsapp|https?:|bucket/i);
    });

    it("downloads through a blob URL with the stored name and revokes it", async () => {
        const createObjectURL = vi.fn(() => "blob:download-1");
        const revokeObjectURL = vi.fn();
        Object.defineProperty(URL, "createObjectURL", {
            configurable: true,
            writable: true,
            value: createObjectURL,
        });
        Object.defineProperty(URL, "revokeObjectURL", {
            configurable: true,
            writable: true,
            value: revokeObjectURL,
        });
        const clicks: Array<{ href: string; download: string }> = [];
        const click = vi
            .spyOn(HTMLAnchorElement.prototype, "click")
            .mockImplementation(function capture(this: HTMLAnchorElement) {
                clicks.push({ href: this.href, download: this.download });
            });
        new FakeServer()
            .respond("GET", "/conversations/conv_1/attachments/att_1", {
                status: 200,
                text: "bytes",
                headers: { "content-type": "application/pdf" },
            })
            .install();

        await downloadAttachment("org_1", "conv_1", "att_1", "exam.pdf");
        expect(createObjectURL).toHaveBeenCalled();
        expect(clicks).toEqual([
            { href: "blob:download-1", download: "exam.pdf" },
        ]);
        await new Promise((resolve) => setTimeout(resolve, 0));
        expect(revokeObjectURL).toHaveBeenCalledWith("blob:download-1");
        click.mockRestore();
    });

    it("triggers a download from an existing blob URL without refetching", () => {
        const clicks: Array<{ href: string; download: string }> = [];
        const click = vi
            .spyOn(HTMLAnchorElement.prototype, "click")
            .mockImplementation(function capture(this: HTMLAnchorElement) {
                clicks.push({ href: this.href, download: this.download });
            });
        triggerBlobDownload("blob:ready-1", "exam.pdf");
        expect(clicks).toEqual([{ href: "blob:ready-1", download: "exam.pdf" }]);
        click.mockRestore();
    });
});
