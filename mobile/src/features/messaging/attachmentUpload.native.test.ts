jest.mock("@console/platform", () =>
    jest.requireActual("../../platform/testPlatform").createMockPlatformModule(),
);

import { configurePlatform, platform } from "@console/platform";
import { setToken } from "@console/api/client";
import { ConversationFileError } from "@console/api/conversationFiles";
import type { SentMessage } from "@console/api/conversation";
import type { InternalMessage } from "@console/api/internalChat";
import {
    uploadConversationAttachment,
    uploadInternalAttachment,
} from "./attachmentUpload.native";
import type { PickedAttachment } from "./AttachmentTray";

class FakeFormData {
    parts: Array<[string, unknown]> = [];

    append(name: string, value: unknown): void {
        this.parts.push([name, value]);
    }
}

type FakeProgressEvent = {
    lengthComputable: boolean;
    loaded: number;
    total: number;
};

class FakeXHR {
    static instances: FakeXHR[] = [];
    method = "";
    url = "";
    headers: Record<string, string> = {};
    body: unknown = null;
    status = 0;
    responseText = "";
    aborted = false;
    upload: { onprogress: ((event: FakeProgressEvent) => void) | null } = {
        onprogress: null,
    };
    onload: (() => void) | null = null;
    onerror: (() => void) | null = null;
    onabort: (() => void) | null = null;
    ontimeout: (() => void) | null = null;

    constructor() {
        FakeXHR.instances.push(this);
    }

    open(method: string, url: string, _async: boolean): void {
        this.method = method;
        this.url = url;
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
        this.upload.onprogress?.({ lengthComputable, loaded, total });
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

const originalXHR = globalThis.XMLHttpRequest;
const originalFormData = globalThis.FormData;
const defaults = platform();

function file(overrides: Partial<PickedAttachment> = {}): PickedAttachment {
    return {
        name: "exam.pdf",
        size: 1000,
        mime: "application/pdf",
        uri: "content://com.android.providers.downloads/document/42",
        ...overrides,
    };
}

function sentMessage(): SentMessage {
    return {
        message: {
            id: "msg_1",
            org_id: "org_1",
            conversation_id: "conv_1",
            direction: "out",
            role: "assistant",
            origin: "human",
            author_id: "user:me",
            author_name: "Marina",
            text: "",
            attachments: [],
            turn_id: null,
            created_at: 100,
        },
        outbox: {
            id: "outbox_1",
            turn_id: "turn_1",
            kind: "file",
            state: "pending",
            created_at: 100,
        },
        conversation: {
            id: "conv_1",
            org_id: "org_1",
            agent_id: null,
            channel: "whatsapp",
            status: "transferred",
            external_peer: "5511999990000",
            summary: null,
            target_department_id: null,
            assignee_id: null,
            version: 3,
            created_at: 1,
            updated_at: 1,
            last_message_at: 1,
        },
        transferred: true,
        repeated: false,
    };
}

function internalMessage(): InternalMessage {
    return {
        id: "int_1",
        org_id: "org_1",
        conversation_id: "conv_d",
        channel: "internal",
        author_id: "user:me",
        author_name: "Marina",
        text: "",
        attachments: [],
        created_at: 100,
    };
}

beforeEach(() => {
    FakeXHR.instances = [];
    (globalThis as Record<string, unknown>).XMLHttpRequest = FakeXHR;
    (globalThis as Record<string, unknown>).FormData = FakeFormData;
    configurePlatform({ apiBase: "http://127.0.0.1:18492" });
    setToken("poph_test_token");
});

afterEach(() => {
    (globalThis as Record<string, unknown>).XMLHttpRequest = originalXHR;
    (globalThis as Record<string, unknown>).FormData = originalFormData;
    configurePlatform(defaults);
    setToken(null);
});

describe("native attachment upload", () => {
    it("uploads a WhatsApp file through its URI with bearer, if-match, caption and progress", async () => {
        const progress: number[] = [];
        const pending = uploadConversationAttachment({
            orgId: "org_1",
            conversationId: "conv_1",
            file: file(),
            clientMessageId: "cmsg_1",
            caption: "Here is the exam",
            ifMatch: 7,
            onProgress: (percent) => progress.push(percent),
        });
        const xhr = FakeXHR.instances[0];
        expect(xhr).toBeDefined();
        expect(xhr?.method).toBe("POST");
        expect(xhr?.url).toBe(
            "http://127.0.0.1:18492/admin/v1/orgs/org_1/conversations/conv_1/files",
        );
        expect(xhr?.headers["authorization"]).toBe("Bearer poph_test_token");
        expect(xhr?.headers["accept"]).toBe("application/json");
        expect(xhr?.headers["if-match"]).toBe("7");
        const form = xhr?.body as FakeFormData;
        expect(form.parts[0]?.[0]).toBe("file");
        expect(form.parts[0]?.[1]).toEqual({
            uri: "content://com.android.providers.downloads/document/42",
            name: "exam.pdf",
            type: "application/pdf",
        });
        expect(form.parts[1]).toEqual(["client_message_id", "cmsg_1"]);
        expect(form.parts[2]).toEqual(["caption", "Here is the exam"]);
        expect(JSON.stringify(form.parts)).not.toContain("ArrayBuffer");
        expect(JSON.stringify(form.parts)).not.toContain("Uint8Array");

        xhr?.emitProgress(250, 1000);
        xhr?.emitProgress(1000, 1000);
        xhr?.emitProgress(500, 0, false);
        expect(progress).toEqual([25, 100, 50]);

        xhr?.respond(201, sentMessage());
        const result = await pending;
        expect(result.message.id).toBe("msg_1");
        expect(result.conversation.version).toBe(3);
    });

    it("uploads an internal file to the internal route without if-match", async () => {
        const pending = uploadInternalAttachment({
            orgId: "org_1",
            conversationId: "conv_d",
            file: file({ name: "sheet.xlsx", mime: "", uri: "file:///cache/sheet.xlsx" }),
            clientMessageId: "cmsg_2",
            caption: "",
        });
        const xhr = FakeXHR.instances[0];
        expect(xhr?.url).toBe(
            "http://127.0.0.1:18492/admin/v1/orgs/org_1/internal-conversations/conv_d/files",
        );
        expect(xhr?.headers["if-match"]).toBeUndefined();
        const form = xhr?.body as FakeFormData;
        expect(form.parts[2]).toBeUndefined();
        expect(form.parts[0]?.[1]).toEqual({
            uri: "file:///cache/sheet.xlsx",
            name: "sheet.xlsx",
            type: "application/octet-stream",
        });
        xhr?.respond(201, internalMessage());
        const message = await pending;
        expect(message.id).toBe("int_1");
    });

    it("maps server, network and timeout failures to typed errors", async () => {
        const tooLarge = uploadConversationAttachment({
            orgId: "org_1",
            conversationId: "conv_1",
            file: file(),
            clientMessageId: "cmsg_3",
        });
        FakeXHR.instances[0]?.respond(413, {
            code: "file_too_large",
            message: "too large",
            details: { limit_bytes: 104_857_600 },
        });
        await expect(tooLarge).rejects.toMatchObject({
            status: 413,
            code: "file_too_large",
            details: { limit_bytes: 104_857_600 },
        });

        const rejectedType = uploadConversationAttachment({
            orgId: "org_1",
            conversationId: "conv_1",
            file: file(),
            clientMessageId: "cmsg_4",
        });
        FakeXHR.instances[1]?.respond(415, { code: "file_type_not_accepted" });
        await expect(rejectedType).rejects.toMatchObject({
            status: 415,
            code: "file_type_not_accepted",
        });

        const unavailable = uploadConversationAttachment({
            orgId: "org_1",
            conversationId: "conv_1",
            file: file(),
            clientMessageId: "cmsg_5",
        });
        FakeXHR.instances[2]?.respond(503, {});
        await expect(unavailable).rejects.toMatchObject({
            status: 503,
            code: "storage_unavailable",
        });

        const closed = uploadInternalAttachment({
            orgId: "org_1",
            conversationId: "conv_d",
            file: file(),
            clientMessageId: "cmsg_6",
        });
        FakeXHR.instances[3]?.respond(409, { code: "conversation_closed" });
        await expect(closed).rejects.toMatchObject({
            status: 409,
            code: "conversation_closed",
        });

        const offline = uploadConversationAttachment({
            orgId: "org_1",
            conversationId: "conv_1",
            file: file(),
            clientMessageId: "cmsg_7",
        });
        FakeXHR.instances[4]?.fail();
        await expect(offline).rejects.toMatchObject({ status: 0, code: "network" });

        const timedOut = uploadConversationAttachment({
            orgId: "org_1",
            conversationId: "conv_1",
            file: file(),
            clientMessageId: "cmsg_8",
        });
        FakeXHR.instances[5]?.ontimeout?.();
        await expect(timedOut).rejects.toMatchObject({ status: 0, code: "network" });
    });

    it("aborts an in-flight upload and rejects without opening when already aborted", async () => {
        const controller = new AbortController();
        const pending = uploadConversationAttachment({
            orgId: "org_1",
            conversationId: "conv_1",
            file: file(),
            clientMessageId: "cmsg_9",
            signal: controller.signal,
        });
        const xhr = FakeXHR.instances[0];
        expect(xhr).toBeDefined();
        controller.abort();
        expect(xhr?.aborted).toBe(true);
        await expect(pending).rejects.toBeInstanceOf(ConversationFileError);
        await expect(pending).rejects.toMatchObject({ code: "aborted" });

        const aborted = new AbortController();
        aborted.abort();
        const count = FakeXHR.instances.length;
        await expect(
            uploadConversationAttachment({
                orgId: "org_1",
                conversationId: "conv_1",
                file: file(),
                clientMessageId: "cmsg_10",
                signal: aborted.signal,
            }),
        ).rejects.toMatchObject({ code: "aborted" });
        expect(FakeXHR.instances).toHaveLength(count);
    });
});
