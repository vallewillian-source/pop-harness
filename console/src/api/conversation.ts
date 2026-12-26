import { request } from "./client";
import { conversationPath, type InboxConversation } from "./inbox";

export const MESSAGE_PAGE_LIMIT = 200;

export const TURN_PAGE_LIMIT = 5;

export type ReactionActor = {
    kind: string;
    name?: string | null;
    operator_actor_id?: string | null;
    operator_name?: string | null;
    participant_number?: number | null;
};

export type ReactionGroup = {
    emoji: string;
    count: number;
    reactors: ReactionActor[];
};

export type MessageReactions = {
    message_id: string;
    reactions: ReactionGroup[];
    reactions_revision: number;
    can_react: boolean;
};

export type ReactionSendResult = {
    message_id: string;
    revision: number;
    can_react: boolean;
    reactions: ReactionGroup[];
};

export type MediaState = "pending" | "ready" | "failed" | (string & {});

export type MediaReason = "expired" | "too_large" | "download_failed" | "storage_low" | (string & {});

export type MediaKind = "image" | "audio" | "video" | "sticker" | "document" | (string & {});

export type ExtractionStatus = "pending" | "ok" | "failed" | "skipped" | (string & {});

export type ExtractionReason =
    | "password"
    | "damaged"
    | "timeout"
    | "too_large"
    | "no_text"
    | "unsupported"
    | "dangerous"
    | (string & {});

export type TranscriptionStatus =
    | "none"
    | "pending"
    | "ok"
    | "failed"
    | "too_long"
    | "unsupported"
    | "disabled"
    | "empty"
    | (string & {});

export type ConversationAttachment = {
    id: string;
    name: string | null;
    url: string | null;
    mime: string | null;
    sizeBytes: number | null;
    mediaState?: MediaState | null;
    mediaReason?: MediaReason | null;
    kind?: MediaKind | null;
    voice?: boolean;
    forwarded?: boolean;
    dangerous?: boolean;
    durationMs?: number | null;
    extractionStatus?: ExtractionStatus | null;
    extractionReason?: ExtractionReason | null;
    extractionTruncated?: boolean;
    transcriptionStatus?: TranscriptionStatus | null;
    transcriptionText?: string | null;
    transcriptionLanguage?: string | null;
    transcriptionModel?: string | null;
    transcriptionCostMicros?: number | null;
};

export type ConversationAttachmentJson = {
    id: string;
    name: string | null;
    mime: string | null;
    size_bytes: number | null;
    url: string | null;
    media_state?: MediaState | null;
    media_reason?: MediaReason | null;
    kind?: MediaKind | null;
    voice?: boolean;
    forwarded?: boolean;
    dangerous?: boolean;
    duration_ms?: number | null;
    extraction_status?: ExtractionStatus | null;
    extraction_reason?: ExtractionReason | null;
    extraction_truncated?: boolean;
    transcription_status?: TranscriptionStatus | null;
    transcription_text?: string | null;
    transcription_language?: string | null;
    transcription_model?: string | null;
    transcription_cost_micros?: number | null;
};

export type ConversationMessage = {
    id: string;
    org_id: string;
    conversation_id: string;
    direction: string;
    role: string;
    origin: string;
    author_id: string | null;
    author_name: string | null;
    text: string | null;
    attachments: ConversationAttachmentJson[] | null;
    turn_id: string | null;
    created_at: number;
    reactions?: ReactionGroup[];
    reactions_revision?: number;
    can_react?: boolean;
};

export type MessagePage = {
    items: ConversationMessage[];
    next_cursor: string | null;
};

export type ConversationTurn = {
    id: string;
    org_id: string;
    conversation_id: string;
    state: string;
    tools: string[];
    error: string | null;
    started_at: number;
    finished_at: number | null;
};

export type TurnPage = {
    items: ConversationTurn[];
    next_cursor: string | null;
};

export type OutboxItem = {
    id: string;
    turn_id: string;
    kind: string;
    state: string;
    created_at: number;
};

export type SentMessage = {
    message: ConversationMessage;
    outbox: OutboxItem;
    conversation: InboxConversation;
    transferred: boolean;
    repeated: boolean;
    reopened?: boolean;
};

export type SendMessageInput = {
    text: string;
    clientMessageId: string;
    attachmentIds?: string[];
    ifMatch?: number;
    replyToMessageId?: string;
};

export type ReplySendOutcome = boolean | "reply_target_not_found";

export function isReplyTargetNotFoundError(error: unknown): boolean {
    const record = error as { code?: unknown } | null;
    return typeof record?.code === "string" && record.code === "reply_target_not_found";
}

export function messagesPath(org: string, conversationId: string): string {
    return `${conversationPath(org, conversationId)}/messages`;
}

export function turnsPath(org: string, conversationId: string): string {
    return `${conversationPath(org, conversationId)}/turns`;
}

export function attachmentPath(
    org: string,
    conversationId: string,
    attachmentId: string,
): string {
    return `${conversationPath(org, conversationId)}/attachments/${encodeURIComponent(
        attachmentId,
    )}`;
}

export async function loadConversation(
    org: string,
    conversationId: string,
): Promise<InboxConversation> {
    return request<InboxConversation>(conversationPath(org, conversationId));
}

export async function loadMessages(
    org: string,
    conversationId: string,
    cursor: string | null = null,
): Promise<MessagePage> {
    const parameters = new URLSearchParams({ limit: String(MESSAGE_PAGE_LIMIT) });
    if (cursor !== null) parameters.set("cursor", cursor);
    return request<MessagePage>(`${messagesPath(org, conversationId)}?${parameters.toString()}`);
}

export async function sendHumanMessage(
    org: string,
    conversationId: string,
    input: SendMessageInput,
): Promise<SentMessage> {
    const body: Record<string, unknown> = {
        text: input.text,
        client_message_id: input.clientMessageId,
        attachment_ids: input.attachmentIds ?? [],
    };
    if (input.replyToMessageId !== undefined && input.replyToMessageId !== "") {
        body["reply_to_message_id"] = input.replyToMessageId;
    }
    return request<SentMessage>(messagesPath(org, conversationId), {
        method: "POST",
        headers:
            input.ifMatch === undefined ? undefined : { "if-match": String(input.ifMatch) },
        body: JSON.stringify(body),
    });
}

export async function takeoverConversation(
    org: string,
    conversationId: string,
): Promise<InboxConversation> {
    return request<InboxConversation>(`${conversationPath(org, conversationId)}/takeover`, {
        method: "POST",
    });
}

export async function handbackConversation(
    org: string,
    conversationId: string,
): Promise<InboxConversation> {
    return request<InboxConversation>(`${conversationPath(org, conversationId)}/handback`, {
        method: "POST",
    });
}

export async function assignConversation(
    org: string,
    conversationId: string,
    actorId: string | null,
): Promise<InboxConversation> {
    return request<InboxConversation>(`${conversationPath(org, conversationId)}/assign`, {
        method: "POST",
        body: JSON.stringify({ actor_id: actorId }),
    });
}

export async function transferConversation(
    org: string,
    conversationId: string,
    departmentId: string | null,
    reason: string,
): Promise<InboxConversation> {
    return request<InboxConversation>(`${conversationPath(org, conversationId)}/transfer`, {
        method: "POST",
        body: JSON.stringify({ department_id: departmentId, reason: reason }),
    });
}

export async function closeConversation(
    org: string,
    conversationId: string,
    version: number,
): Promise<InboxConversation> {
    return request<InboxConversation>(`${conversationPath(org, conversationId)}/close`, {
        method: "POST",
        headers: { "if-match": String(version) },
    });
}

export async function reopenConversation(
    org: string,
    conversationId: string,
    version: number,
): Promise<InboxConversation> {
    return request<InboxConversation>(`${conversationPath(org, conversationId)}/reopen`, {
        method: "POST",
        headers: { "if-match": String(version) },
    });
}

export const REACTIONS_BATCH_LIMIT = 100;

export const REACTION_DEBOUNCE_MS = 50;

export function reactionsPath(org: string, conversationId: string): string {
    return `${conversationPath(org, conversationId)}/reactions`;
}

export function messageReactionPath(
    org: string,
    conversationId: string,
    messageId: string,
): string {
    return `${messagesPath(org, conversationId)}/${encodeURIComponent(messageId)}/reaction`;
}

export async function loadMessageReactions(
    org: string,
    conversationId: string,
    messageIds: string[],
): Promise<MessageReactions[]> {
    const collected: MessageReactions[] = [];
    for (let start = 0; start < messageIds.length; start += REACTIONS_BATCH_LIMIT) {
        const slice = messageIds.slice(start, start + REACTIONS_BATCH_LIMIT);
        if (slice.length === 0) continue;
        const parameters = new URLSearchParams({ message_ids: slice.join(",") });
        const page = await request<{ items: MessageReactions[] }>(
            `${reactionsPath(org, conversationId)}?${parameters.toString()}`,
        );
        collected.push(...page.items);
    }
    return collected;
}

export async function setMessageReaction(
    org: string,
    conversationId: string,
    messageId: string,
    emoji: string,
): Promise<ReactionSendResult> {
    return request<ReactionSendResult>(messageReactionPath(org, conversationId, messageId), {
        method: "PUT",
        body: JSON.stringify({ emoji }),
    });
}

export async function removeMessageReaction(
    org: string,
    conversationId: string,
    messageId: string,
): Promise<ReactionSendResult> {
    return request<ReactionSendResult>(messageReactionPath(org, conversationId, messageId), {
        method: "DELETE",
    });
}

export async function loadTurns(
    org: string,
    conversationId: string,
    limit: number = TURN_PAGE_LIMIT,
): Promise<TurnPage> {
    return request<TurnPage>(`${turnsPath(org, conversationId)}?limit=${limit}`);
}
