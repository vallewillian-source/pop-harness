import { request } from "./client";
import { conversationPath, type InboxConversation } from "./inbox";

export const MESSAGE_PAGE_LIMIT = 200;

export const TURN_PAGE_LIMIT = 5;

export type ConversationAttachment = {
    id: string;
    name: string | null;
    url: string | null;
    mime: string | null;
    sizeBytes: number | null;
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
    attachments: unknown;
    turn_id: string | null;
    created_at: number;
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
};

export type SendMessageInput = {
    text: string;
    clientMessageId: string;
    attachmentIds?: string[];
    ifMatch?: number;
};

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
    return request<SentMessage>(messagesPath(org, conversationId), {
        method: "POST",
        headers:
            input.ifMatch === undefined ? undefined : { "if-match": String(input.ifMatch) },
        body: JSON.stringify({
            text: input.text,
            client_message_id: input.clientMessageId,
            attachment_ids: input.attachmentIds ?? [],
        }),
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

export async function loadTurns(
    org: string,
    conversationId: string,
    limit: number = TURN_PAGE_LIMIT,
): Promise<TurnPage> {
    return request<TurnPage>(`${turnsPath(org, conversationId)}?limit=${limit}`);
}
