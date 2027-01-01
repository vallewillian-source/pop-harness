import type { TranslationKey } from "../../i18n/catalog";
import type { SessionRole } from "../../session/access";
import type {
    ConversationAttachment,
    ConversationMessage,
    ConversationTurn,
    MessageReactions,
    ReactionActor,
    ReactionGroup,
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
    agentId?: string | null,
): ConversationAbilities {
    if (!canWrite) return { ...VIEWER_ABILITIES };
    return {
        ...WRITER_ABILITIES,
        canHandback: agentId !== null,
        canAssignOthers: managersOthers(role),
    };
}

export function conversationActionErrorKey(error: unknown): TranslationKey {
    const record = error as { status?: unknown; code?: unknown } | null;
    const status = typeof record?.status === "number" ? record.status : 0;
    const code = typeof record?.code === "string" ? record.code : "";
    if (status === 409 && code === "conversation_without_assistant") {
        return "conversation.errorWithoutAssistant";
    }
    return "conversation.actionFailed";
}

export const AUTO_REOPEN_CHANNELS = ["whatsapp", "site", "test"] as const;

export function canReopenBySending(
    status: string | null | undefined,
    channel: string | null | undefined,
    abilities: ConversationAbilities,
): boolean {
    return (
        status === "closed" &&
        abilities.canReply &&
        abilities.canTakeover &&
        channel !== null &&
        channel !== undefined &&
        (AUTO_REOPEN_CHANNELS as readonly string[]).includes(channel)
    );
}

export function composerFocusRequested(state: unknown): boolean {
    if (state === null || typeof state !== "object") return false;
    return (state as { focusComposer?: unknown }).focusComposer === true;
}

export type MessageSide = "in" | "agent" | "human" | "system";

export function normalizeEmoji(emoji: string): string {
    return emoji.replace(/\uFE0F/g, "").normalize("NFC");
}

export function sameEmoji(left: string | null, right: string | null): boolean {
    if (left === null || right === null) return left === right;
    return normalizeEmoji(left) === normalizeEmoji(right);
}

export function messageReactions(message: ConversationMessage): ReactionGroup[] {
    return message.reactions ?? [];
}

export function messageRevision(message: ConversationMessage): number {
    const revision = message.reactions_revision ?? 0;
    return Number.isSafeInteger(revision) && revision > 0 ? revision : 0;
}

export function ownReaction(groups: ReactionGroup[]): string | null {
    for (const group of groups) {
        if (group.reactors.some((reactor) => reactor.kind === "account")) return group.emoji;
    }
    return null;
}

export function reactionTotal(groups: ReactionGroup[]): number {
    return groups.reduce(
        (sum, group) => sum + (Number.isFinite(group.count) ? group.count : group.reactors.length),
        0,
    );
}

export function withOwnReaction(
    groups: ReactionGroup[],
    emoji: string | null,
    actor: ReactionActor,
): ReactionGroup[] {
    const next: ReactionGroup[] = [];
    for (const group of groups) {
        const reactors = group.reactors.filter((reactor) => reactor.kind !== "account");
        if (emoji !== null && sameEmoji(group.emoji, emoji)) {
            next.push({ emoji: group.emoji, count: reactors.length + 1, reactors: [...reactors, actor] });
        } else if (reactors.length > 0) {
            next.push({ emoji: group.emoji, count: reactors.length, reactors });
        }
    }
    if (emoji !== null && !next.some((group) => sameEmoji(group.emoji, emoji))) {
        next.push({ emoji, count: 1, reactors: [actor] });
    }
    return next;
}

export function patchMessageReactions(
    messages: ConversationMessage[],
    patch: MessageReactions,
): ConversationMessage[] {
    let changed = false;
    const next = messages.map((message) => {
        if (message.id !== patch.message_id) return message;
        if (patch.reactions_revision < messageRevision(message)) return message;
        changed = true;
        return {
            ...message,
            reactions: patch.reactions,
            reactions_revision: patch.reactions_revision,
            can_react: patch.can_react,
        };
    });
    return changed ? next : messages;
}

export function patchOneMessageReactions(
    message: ConversationMessage,
    patch: MessageReactions,
): ConversationMessage {
    if (patch.reactions_revision < messageRevision(message)) return message;
    return {
        ...message,
        reactions: patch.reactions,
        reactions_revision: patch.reactions_revision,
        can_react: patch.can_react,
    };
}

export function reactionErrorKey(error: unknown): TranslationKey {
    const record = error as { status?: unknown; code?: unknown } | null;
    const status = typeof record?.status === "number" ? record.status : 0;
    const code = typeof record?.code === "string" ? record.code : "";
    if (status === 400) return "conversation.reactions.errorInvalid";
    if (status === 403) return "conversation.reactions.errorReadOnly";
    if (status === 404) return "conversation.reactions.errorNotVisible";
    if (status === 409) {
        if (code === "conversation_closed") return "conversation.reactions.errorClosed";
        if (code === "channel_disconnected") return "conversation.reactions.errorDisconnected";
        return "conversation.reactions.errorUnavailable";
    }
    if (status === 502) return "conversation.reactions.errorChannel";
    if (status === 504) return "conversation.reactions.errorUnknown";
    return "conversation.reactions.errorGeneric";
}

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

function isActorIdName(name: string, authorId: string | null): boolean {
    if (authorId === null || authorId === "") return false;
    if (name === authorId) return true;
    if (authorId.startsWith("user:") && name === authorId.slice("user:".length)) return true;
    if (authorId.startsWith("global:") && name === authorId.slice("global:".length)) {
        return true;
    }
    return false;
}

export function authorName(
    message: ConversationMessage,
    fallback: string,
): string {
    const name = message.author_name?.trim() ?? "";
    if (name === "") return fallback;
    if (!isActorIdName(name, message.author_id)) return name;
    const cleanFallback = fallback.trim();
    if (cleanFallback !== "" && !isActorIdName(cleanFallback, message.author_id)) {
        return fallback;
    }
    return name;
}

export function isAiActive(
    status: string,
    assigneeId: string | null | undefined,
): boolean {
    return status === "open" && (assigneeId ?? "") === "";
}

export type DevicePausedConversation = {
    status: string;
    assignee_id?: string | null;
    agent_id?: string | null;
    last_message?: { origin: string } | null;
};

export function isDevicePaused(
    conversation: DevicePausedConversation | null | undefined,
): boolean {
    return (
        conversation !== null &&
        conversation !== undefined &&
        conversation.status === "transferred" &&
        (conversation.assignee_id ?? "") === "" &&
        (conversation.agent_id ?? "") !== "" &&
        conversation.last_message?.origin === "device"
    );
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

function attachmentBoolean(record: Record<string, unknown>, keys: string[]): boolean | undefined {
    for (const key of keys) {
        const value = record[key];
        if (typeof value === "boolean") return value;
    }
    return undefined;
}

function attachmentNumber(record: Record<string, unknown>, keys: string[]): number | null | undefined {
    for (const key of keys) {
        const value = record[key];
        if (value === null) return null;
        if (typeof value === "number" && Number.isFinite(value)) return value;
    }
    return undefined;
}

function withDefined(
    base: ConversationAttachment,
    extra: Record<string, unknown>,
): ConversationAttachment {
    const result: Record<string, unknown> = { ...base };
    for (const [key, value] of Object.entries(extra)) {
        if (value !== undefined && value !== null) result[key] = value;
    }
    return result as ConversationAttachment;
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
    const base: ConversationAttachment = { id, name, url, mime, sizeBytes: attachmentSize(record) };
    return withDefined(base, {
        mediaState: attachmentText(record, ["media_state", "mediaState"]),
        mediaReason: attachmentText(record, ["media_reason", "mediaReason"]),
        kind: attachmentText(record, ["kind"]),
        voice: attachmentBoolean(record, ["voice"]),
        forwarded: attachmentBoolean(record, ["forwarded"]),
        dangerous: attachmentBoolean(record, ["dangerous"]),
        durationMs: attachmentNumber(record, ["duration_ms", "durationMs"]),
        extractionStatus: attachmentText(record, ["extraction_status", "extractionStatus"]),
        extractionReason: attachmentText(record, ["extraction_reason", "extractionReason"]),
        extractionTruncated: attachmentBoolean(record, ["extraction_truncated", "extractionTruncated"]),
        transcriptionStatus: attachmentText(record, [
            "transcription_status",
            "transcriptionStatus",
        ]),
        transcriptionText: attachmentText(record, ["transcription_text", "transcriptionText"]),
        transcriptionLanguage: attachmentText(record, [
            "transcription_language",
            "transcriptionLanguage",
        ]),
        transcriptionModel: attachmentText(record, [
            "transcription_model",
            "transcriptionModel",
        ]),
        transcriptionCostMicros: attachmentNumber(record, [
            "transcription_cost_micros",
            "transcriptionCostMicros",
        ]),
    });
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
