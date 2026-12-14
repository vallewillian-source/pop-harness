import type { TranslationKey } from "../../i18n/catalog";
import type { SessionRole } from "../../session/access";
import type {
    ConversationAttachment,
    ConversationMessage,
    ConversationTurn,
} from "../../api/conversation";

export type ConversationAbilities = {
    canReply: boolean;
    canTakeover: boolean;
    canHandback: boolean;
    canAssignSelf: boolean;
    canAssignOthers: boolean;
    canClose: boolean;
    canReopen: boolean;
    canMarkRead: boolean;
};

const VIEWER_ABILITIES: ConversationAbilities = {
    canReply: false,
    canTakeover: false,
    canHandback: false,
    canAssignSelf: false,
    canAssignOthers: false,
    canClose: false,
    canReopen: false,
    canMarkRead: true,
};

const WRITER_ABILITIES: ConversationAbilities = {
    canReply: true,
    canTakeover: true,
    canHandback: true,
    canAssignSelf: true,
    canAssignOthers: false,
    canClose: true,
    canReopen: true,
    canMarkRead: true,
};

function managersOthers(role: SessionRole | null): boolean {
    return role === "manager" || role === "admin" || role === "owner";
}

export function conversationAbilities(
    role: SessionRole | null,
    canWrite: boolean,
): ConversationAbilities {
    if (!canWrite) return { ...VIEWER_ABILITIES };
    return { ...WRITER_ABILITIES, canAssignOthers: managersOthers(role) };
}

export type MessageSide = "in" | "agent" | "human" | "system";

export function messageSide(message: ConversationMessage): MessageSide {
    if (message.role === "system" || message.origin === "system") return "system";
    if (message.direction === "in") return "in";
    if (message.origin === "agent") return "agent";
    return "human";
}

export function authorTagKey(side: MessageSide): TranslationKey {
    switch (side) {
        case "in":
            return "conversation.authorClientTag";
        case "agent":
            return "conversation.authorAgentTag";
        case "human":
            return "conversation.authorHumanTag";
        case "system":
            return "conversation.authorSystemTag";
    }
}

export function isVersionConflict(error: unknown): boolean {
    const status = (error as { status?: unknown } | null)?.status;
    return status === 409 || status === 412;
}

export function authorName(
    message: ConversationMessage,
    fallback: string,
): string {
    const name = message.author_name?.trim() ?? "";
    return name === "" ? fallback : name;
}

export function isAiActive(
    status: string,
    assigneeId: string | null | undefined,
): boolean {
    return status === "open" && (assigneeId ?? "") === "";
}

export function conversationOwner(
    status: string,
    assigneeId: string | null | undefined,
): "human" | "ai" | "queue" | "closed" {
    if (status === "closed") return "closed";
    if ((assigneeId ?? "") !== "") return "human";
    if (status === "transferred") return "queue";
    return "ai";
}

function attachmentField(record: Record<string, unknown>, keys: string[]): unknown {
    for (const key of keys) {
        const value = record[key];
        if (value !== undefined && value !== null && value !== "") return value;
    }
    return undefined;
}

function attachmentText(record: Record<string, unknown>, keys: string[]): string | null {
    const value = attachmentField(record, keys);
    if (typeof value === "string") return value;
    if (typeof value === "number") return String(value);
    return null;
}

function attachmentSize(record: Record<string, unknown>): number | null {
    const value = attachmentField(record, ["size_bytes", "sizeBytes", "size"]);
    return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function attachmentOf(value: unknown, index: number): ConversationAttachment | null {
    if (typeof value === "string") {
        const id = value.trim();
        return id === ""
            ? null
            : { id, name: null, url: null, mime: null, sizeBytes: null };
    }
    if (value === null || typeof value !== "object") return null;
    const record = value as Record<string, unknown>;
    const id = attachmentText(record, ["id", "attachment_id", "attachmentId"]) ?? `attachment-${index}`;
    const url = attachmentText(record, ["url", "href", "signed_url", "signedUrl", "content_url"]);
    const name = attachmentText(record, ["name", "filename", "file_name"]);
    const mime = attachmentText(record, ["mime", "mime_type", "content_type"]);
    return { id, name, url, mime, sizeBytes: attachmentSize(record) };
}

export function parseAttachments(value: unknown): ConversationAttachment[] {
    if (value === null || value === undefined) return [];
    const raw = Array.isArray(value)
        ? value
        : typeof value === "object" && Array.isArray((value as Record<string, unknown>)["items"])
          ? ((value as Record<string, unknown>)["items"] as unknown[])
          : typeof value === "object" &&
              Array.isArray((value as Record<string, unknown>)["attachments"])
            ? ((value as Record<string, unknown>)["attachments"] as unknown[])
            : [];
    const parsed: ConversationAttachment[] = [];
    raw.forEach((entry, index) => {
        const attachment = attachmentOf(entry, index);
        if (attachment !== null) parsed.push(attachment);
    });
    return parsed;
}

export function mergeMessages(
    previous: ConversationMessage[],
    incoming: ConversationMessage[],
): ConversationMessage[] {
    const byId = new Map<string, ConversationMessage>();
    for (const message of previous) byId.set(message.id, message);
    for (const message of incoming) byId.set(message.id, message);
    return Array.from(byId.values()).sort((left, right) => {
        if (left.created_at !== right.created_at) return left.created_at - right.created_at;
        return left.id < right.id ? -1 : left.id > right.id ? 1 : 0;
    });
}

export function unreadDividerIndex(
    messages: ConversationMessage[],
    marker: string | null,
    unread: number,
    viewerId: string | null = null,
): number {
    const foreign = (message: ConversationMessage) =>
        viewerId === null || message.author_id !== viewerId;
    if (marker !== null) {
        return messages.findIndex((message) => message.id > marker && foreign(message));
    }
    if (unread <= 0) return -1;
    let seen = 0;
    for (let index = messages.length - 1; index >= 0; index -= 1) {
        const message = messages[index];
        if (message === undefined || !foreign(message)) continue;
        seen += 1;
        if (seen >= unread) return index;
    }
    return -1;
}

export function runningTurn(turns: ConversationTurn[]): ConversationTurn | null {
    const last = turns[turns.length - 1];
    if (last === undefined) return null;
    return last.state === "running" ? last : null;
}

export function newClientMessageId(): string {
    const source = globalThis.crypto;
    if (source !== undefined && typeof source.randomUUID === "function") {
        return `cmsg_${source.randomUUID()}`;
    }
    return `cmsg_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 10)}`;
}

export function turnIsStreaming(
    turn: ConversationTurn | null,
    messages: ConversationMessage[],
): boolean {
    if (turn === null) return false;
    return !messages.some((message) => message.turn_id === turn.id);
}
