
import { describe, expect, it } from "vitest";
import {
    attachmentPath,
    agentFilePath,
    readAsDataUrl,
    headerName,
    clientAttachmentOrigin,
    agentFileOrigin,
    canSeeOnScreen,
    sendLabel,
} from "./testFile";

describe("headerName", () => {
    it("prefers filename* in UTF-8 (accent and space)", () => {
        expect(
            headerName("inline; filename=\"Report HR46b\"; filename*=UTF-8''Report%20HR46b"),
        ).toBe("Report HR46b");
        expect(headerName("attachment; filename*=UTF-8''Delivery%20procedure%20(v2).pdf")).toBe(
            "Delivery procedure (v2).pdf",
        );
    });

    it("falls back to the quoted filename when there is no filename*", () => {
        expect(headerName('attachment; filename="a b.pdf"')).toBe("a b.pdf");
    });

    it("accepts an unquoted filename and undoes the escape in the name", () => {
        expect(headerName("attachment; filename=report.png")).toBe("report.png");
        expect(headerName('attachment; filename="x\\"y.pdf"')).toBe('x"y.pdf');
    });

    it("a malformed percent escapes falls back to the plain filename", () => {
        expect(headerName("attachment; filename=\"safe.pdf\"; filename*=UTF-8''%E0%A4%A")).toBe(
            "safe.pdf",
        );
    });

    it("with no header or no name returns null", () => {
        expect(headerName(null)).toBeNull();
        expect(headerName("inline")).toBeNull();
    });
});

describe("attachmentPath", () => {
    it("builds the path with org, agent, conversation, message and attachment, escaped", () => {
        expect(attachmentPath("org 1", "ag/1", "conv_1", "m1", "anx_1")).toBe(
            "/admin/v1/orgs/org%201/agents/ag%2F1/test-chat/conv_1/messages/m1/attachments/anx_1/content",
        );
    });
});

describe("canSeeOnScreen", () => {
    it("only an image has a preview; PDF and Office do not", () => {
        expect(canSeeOnScreen("image/png")).toBe(true);
        expect(canSeeOnScreen("IMAGE/JPEG")).toBe(true);
        expect(canSeeOnScreen("image/webp")).toBe(true);
        expect(canSeeOnScreen("application/pdf")).toBe(false);
        expect(canSeeOnScreen("application/vnd.openxmlformats-officedocument.wordprocessingml.document")).toBe(false);
        expect(canSeeOnScreen("image/svg+xml")).toBe(false);
    });
});

describe("readAsDataUrl", () => {
    it("converts the bytes into a data URL with the recorded type", async () => {
        const bytes = new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]);
        const file = await new Response(bytes).blob();
        const url = await readAsDataUrl(file, "image/png");
        expect(url).toBe("data:image/png;base64,iVBORw0KGgo=");
    });

    it("works with a file larger than one conversion chunk", async () => {
        const bytes = new Uint8Array(0x8000 * 2 + 5).fill(7);
        const file = await new Response(bytes).blob();
        const url = await readAsDataUrl(file, "image/gif");
        const base64 = url.slice("data:image/gif;base64,".length);
        expect(atob(base64)).toHaveLength(bytes.length);
    });
});

describe("agentFilePath (HR-46e)", () => {
    it("uses the library file_id, not the queue item id", () => {
        expect(agentFilePath("org_1", "ag_1", "arq_9")).toBe(
            "/admin/v1/orgs/org_1/agents/ag_1/files/arq_9/content",
        );
    });
});

describe("file origins (HR-46e)", () => {
    it("the agent file comes from the library, with the item key and the 'agent' origin", () => {
        const origin = agentFileOrigin("org_1", "ag_1", {
            id: "env_1",
            "file_id": "arq_9",
            name: "Catalog.pdf",
            mime: "application/pdf",
        });
        expect(origin).toEqual({
            key: "send:env_1",
            name: "Catalog.pdf",
            mime: "application/pdf",
            from: "agent",
            "path": "/admin/v1/orgs/org_1/agents/ag_1/files/arq_9/content",
        });
    });

    it("the client attachment comes from the conversation history, with the 'client' origin", () => {
        const origin = clientAttachmentOrigin("org_1", "ag_1", "conv_1", "m1", {
            id: "anx_1",
            name: "report.png",
            mime: "image/png",
        });
        expect(origin.from).toBe("client");
        expect(origin.key).toBe("attachment:anx_1");
        expect(origin["path"]).toBe(
            "/admin/v1/orgs/org_1/agents/ag_1/test-chat/conv_1/messages/m1/attachments/anx_1/content",
        );
    });
});

describe("sendLabel (HR-46e)", () => {
    it("translates the four queue states and returns the others as they came", () => {
        expect(sendLabel("sent")).toBe("sent");
        expect(sendLabel("pending")).toBe("queued to send");
        expect(sendLabel("sending")).toBe("queued to send");
        expect(sendLabel("failed")).toBe("failed to send");
        expect(sendLabel("other")).toBe("other");
    });
});
