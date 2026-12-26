import type {
    ReplyAuthor,
    ReplyKind,
    ReplySourceMessage,
    ReplyTarget,
    ReplyTargetOptions,
    ReplyThumbnail,
} from "./types";

const CODE_MARK = "\uE000";

function protectCodeSpans(source: string): { text: string; spans: string[] } {
    const spans: string[] = [];
    const keep = (_whole: string, code: string): string => {
        spans.push(code.trim());
        return `${CODE_MARK}${spans.length - 1}${CODE_MARK}`;
    };
    const text = source
        .replace(/``([^`]*)``/g, keep)
        .replace(/`([^`\n]+)`/g, keep);
    return { text, spans };
}

function inlinePlain(line: string): string {
    let out = line;
    out = out.replace(/!\[([^\]]*)\]\([^)]*\)/g, "$1");
    out = out.replace(/\[([^\]]+)\]\([^)]*\)/g, "$1");
    out = out.replace(/\[([^\]]+)\]\[[^\]]*\]/g, "$1");
    out = out.replace(/<((?:[A-Za-z][A-Za-z0-9+.-]*):[^<>\s]+)>/g, "$1");
    out = out.replace(/<([^<>\s]+@[^<>\s]+)>/g, "$1");
    out = out.replace(/<\/?[A-Za-z][^<>]*>/g, "");
    out = out.replace(/\*\*([^*]+)\*\*/g, "$1");
    out = out.replace(/__([^_]+)__/g, "$1");
    out = out.replace(/~~([^~]+)~~/g, "$1");
    out = out.replace(/(?<![*\w])\*(?!\s)([^*\n]+?)(?<!\s)\*(?![*\w])/g, "$1");
    out = out.replace(/(?<![_\w])_(?!\s)([^_\n]+?)(?<!\s)_(?![_\w])/g, "$1");
    out = out.replace(/(?<![~\w])~(?!\s)([^~\n]+?)(?<!\s)~(?![~\w])/g, "$1");
    return out;
}

export function replyPlainText(text: string | null | undefined): string {
    if (!text) return "";
    const normalized = text.replace(/\r\n?/g, "\n");
    const kept: Array<{ line: string; raw: boolean }> = [];
    let inFence = false;
    for (const rawLine of normalized.split("\n")) {
        if (/^(`{3,}|~{3,})/.test(rawLine.trimStart())) {
            inFence = !inFence;
            continue;
        }
        kept.push({ line: rawLine, raw: inFence });
    }
    const { text: protectedText, spans } = protectCodeSpans(
        kept.map((entry) => entry.line).join("\n"),
    );
    const protectedLines = protectedText.split("\n");
    const lines = kept.map((entry, index) => {
        const line = protectedLines[index] ?? "";
        if (entry.raw) return line;
        let out = line;
        out = out.replace(/^\s{0,3}#{1,6}\s+/, "");
        out = out.replace(/^\s*>\s?/, "");
        out = out.replace(/^\s*(?:[-*+]\s+|\d+[.)]\s+)/, "");
        return inlinePlain(out);
    });
    return lines
        .join(" ")
        .replace(/\s+/g, " ")
        .trim()
        .replace(/\uE000(\d+)\uE000/g, (_whole, index: string) => spans[Number(index)] ?? "");
}

function recordOf(value: unknown): Record<string, unknown> | null {
    if (typeof value !== "object" || value === null || Array.isArray(value)) return null;
    return value as Record<string, unknown>;
}

function firstAttachment(value: unknown): Record<string, unknown> | null {
    if (Array.isArray(value)) {
        if (value.length === 0) return null;
        return recordOf(value[0]);
    }
    const record = recordOf(value);
    if (record === null) return null;
    if (Array.isArray(record["items"])) return firstAttachment(record["items"]);
    if (Array.isArray(record["attachments"])) return firstAttachment(record["attachments"]);
    return record;
}

function attText(record: Record<string, unknown>, keys: string[]): string | null {
    for (const key of keys) {
        const value = record[key];
        if (typeof value === "string" && value.trim() !== "") return value.trim();
        if (typeof value === "number" && Number.isFinite(value)) return String(value);
    }
    return null;
}

function attBool(record: Record<string, unknown>, keys: string[]): boolean {
    for (const key of keys) {
        if (record[key] === true) return true;
    }
    return false;
}

function attNumber(record: Record<string, unknown>, keys: string[]): number | null {
    for (const key of keys) {
        const value = record[key];
        if (typeof value === "number" && Number.isFinite(value)) return value;
        if (value === null) return null;
    }
    return null;
}

function kindFromAttachment(record: Record<string, unknown>): ReplyKind {
    const rawKind = attText(record, ["kind"])?.toLowerCase() ?? "";
    const mime = attText(record, ["mime", "mime_type", "mimeType", "content_type"])?.toLowerCase() ?? "";
    const voice = attBool(record, ["voice"]) || attText(record, ["badge"]) === "voice";
    switch (rawKind) {
        case "image":
            return mime === "image/gif" ? "gif" : "image";
        case "video":
            return "video";
        case "gif":
            return "gif";
        case "sticker":
            return "sticker";
        case "audio":
            return voice ? "voice" : "audio";
        case "document":
        case "file":
        case "pdf":
            return "document";
        default:
            break;
    }
    if (mime.startsWith("image/gif")) return "gif";
    if (mime.startsWith("image/")) return "image";
    if (mime.startsWith("video/")) return "video";
    if (mime.startsWith("audio/")) return voice ? "voice" : "audio";
    if (
        mime.startsWith("application/") ||
        mime.startsWith("text/") ||
        mime === "application/octet-stream"
    ) {
        return "document";
    }
    return "other";
}

function thumbnailOf(record: Record<string, unknown>): ReplyThumbnail | null {
    const thumb = recordOf(record["thumbnail"]);
    if (thumb === null) return null;
    const mime = thumb["mime"];
    const data = thumb["data"];
    if (typeof mime !== "string" || typeof data !== "string") return null;
    return { mime, data };
}

function authorFromMessage(
    message: ReplySourceMessage,
    options: ReplyTargetOptions,
): ReplyAuthor {
    const name = message.author_name?.trim() ?? "";
    const fallback = options.fallbackAuthorName?.trim() ?? "";
    const displayName = name !== "" ? name : fallback !== "" ? fallback : null;
    if (message.channel === "internal") {
        return {
            kind: "member",
            id: message.author_id ?? null,
            name: displayName,
            participant_number: null,
        };
    }
    if (message.role === "system" || message.origin === "system") {
        return { kind: "unknown", id: null, name: null, participant_number: null };
    }
    if (message.direction === "in") {
        return { kind: "contact", id: null, name: displayName, participant_number: null };
    }
    if (message.origin === "device") {
        return { kind: "account", id: null, name: displayName, participant_number: null };
    }
    if (message.origin === "agent") {
        return { kind: "agent", id: null, name: displayName, participant_number: null };
    }
    return {
        kind: "member",
        id: message.author_id ?? null,
        name: displayName,
        participant_number: null,
    };
}

export function targetFromMessage(
    message: ReplySourceMessage,
    options: ReplyTargetOptions = {},
): ReplyTarget {
    const attachment = firstAttachment(message.attachments);
    const caption = replyPlainText(message.text);
    const extractionReason = attachment
        ? attText(attachment, ["extraction_reason", "extractionReason"])
        : null;
    return {
        message_id: message.id,
        author: authorFromMessage(message, options),
        kind: attachment ? kindFromAttachment(attachment) : "text",
        text: caption === "" ? null : caption,
        duration_ms: attachment ? attNumber(attachment, ["duration_ms", "durationMs"]) : null,
        file_name: attachment
            ? attText(attachment, ["name", "file_name", "filename"])
            : null,
        protected: attachment
            ? attBool(attachment, ["protected"]) || extractionReason === "password"
            : false,
        thumbnail: attachment ? thumbnailOf(attachment) : null,
    };
}
