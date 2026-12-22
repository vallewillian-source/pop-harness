
import { translate } from "../i18n";
import { requestBytes } from "./client";

const IMAGE_TYPES = new Set(["image/jpeg", "image/png", "image/gif", "image/webp"]);

export type FileOrigin = {
    key: string;
    name: string;
    mime: string;
    from: "client" | "agent";
    "path": string;
};

export type DownloadedFile = {
    blob: Blob;
    name: string | null;
};

export function attachmentPath(
    org: string,
    agent: string,
    conversation: string,
    message: string,
    attachment: string,
): string {
    return (
        `/admin/v1/orgs/${encodeURIComponent(org)}/agents/${encodeURIComponent(agent)}` +
        `/test-chat/${encodeURIComponent(conversation)}/messages/${encodeURIComponent(message)}` +
        `/attachments/${encodeURIComponent(attachment)}/content`
    );
}

export function canSeeOnScreen(mime: string): boolean {
    return IMAGE_TYPES.has(mime.toLowerCase());
}

export function headerName(value: string | null): string | null {
    if (!value) return null;

    const extended = /filename\*\s*=\s*UTF-8\x27\x27([^;]+)/i.exec(value);
    if (extended?.[1]) {
        try {
            const name = decodeURIComponent(extended[1].trim());
            if (name) return name;
        } catch {
        }
    }

    const simple =
        /filename\s*=\s*\x22((?:[^\x22\\]|\\.)*)\x22/i.exec(value) ?? /filename\s*=\s*([^;]+)/i.exec(value);
    const name = simple?.[1]?.trim().replace(/\\(.)/g, "$1");
    return name ? name : null;
}

export function agentFilePath(org: string, agent: string, file: string): string {
    return (
        `/admin/v1/orgs/${encodeURIComponent(org)}/agents/${encodeURIComponent(agent)}` +
        `/files/${encodeURIComponent(file)}/content`
    );
}

export function clientAttachmentOrigin(
    org: string,
    agent: string,
    conversation: string,
    message: string,
    attachment: { id: string; name: string; mime: string },
): FileOrigin {
    return {
        key: `attachment:${attachment.id}`,
        name: attachment.name,
        mime: attachment.mime,
        from: "client",
        "path": attachmentPath(org, agent, conversation, message, attachment.id),
    };
}

export function agentFileOrigin(
    org: string,
    agent: string,
    file: { id: string; "file_id": string; name: string; mime: string },
): FileOrigin {
    return {
        key: `send:${file.id}`,
        name: file.name,
        mime: file.mime,
        from: "agent",
        "path": agentFilePath(org, agent, file["file_id"]),
    };
}

export function sendLabel(state: string): string {
    switch (state) {
        case "sent":
            return translate("testChat.uploadSent");
        case "pending":
        case "sending":
            return translate("testChat.uploadQueued");
        case "failed":
            return translate("testChat.uploadFailed");
        default:
            return state;
    }
}

export async function downloadContent(path: string): Promise<DownloadedFile> {
    const response = await requestBytes(path);
    return {
        blob: response.blob,
        name: headerName(response.headers.get("content-disposition")),
    };
}

export async function downloadTestAttachment(
    org: string,
    agent: string,
    conversation: string,
    message: string,
    attachment: string,
): Promise<DownloadedFile> {
    return downloadContent(attachmentPath(org, agent, conversation, message, attachment));
}

async function readBlobBytes(file: Blob): Promise<Uint8Array> {
    if (typeof file.arrayBuffer === "function") {
        return new Uint8Array(await file.arrayBuffer());
    }
    return await new Promise<Uint8Array>((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(new Uint8Array(reader.result as ArrayBuffer));
        reader.onerror = () => reject(reader.error ?? new Error("file content unavailable"));
        reader.readAsArrayBuffer(file);
    });
}

export async function readAsDataUrl(file: Blob, mime: string): Promise<string> {
    const bytes = await readBlobBytes(file);
    let binary = "";
    for (let start = 0; start < bytes.length; start += 0x8000) {
        binary += String.fromCharCode(...bytes.subarray(start, start + 0x8000));
    }
    return `data:${mime};base64,${btoa(binary)}`;
}
