import { request } from "./client";
import type { ConversationAttachmentJson } from "./conversation";
import type { InboxLastMessageMedia } from "./inbox";
import type { MessageReply } from "../replies/types";

export const INTERNAL_PAGE_LIMIT = 200;

export const INTERNAL_ROLE_CREATOR = "creator";

export const INTERNAL_CHANNEL = "internal";

export type InternalConversationType = "direct" | "group";

export type InternalParticipant = {
    actor_id: string;
    role: string;
    added_at: number;
    display_name?: string | null;
};

export type InternalLastMessage = {
    id: string;
    author_id: string;
    author_name: string | null;
    text: string;
    created_at: number;
    media?: InboxLastMessageMedia | null;
};

export type InternalConversation = {
    id: string;
    org_id: string;
    channel: string;
    title: string | null;
    type: InternalConversationType | string;
    created_by: string | null;
    participants: InternalParticipant[];
    created_at: number;
    updated_at: number;
    last_message_at: number | null;
    last_message?: InternalLastMessage | null;
    unread?: number;
    event_seq?: number;
};

export type InternalMessage = {
    id: string;
    org_id: string;
    conversation_id: string;
    channel: string;
    author_id: string | null;
    author_name: string | null;
    text: string;
    attachments?: ConversationAttachmentJson[] | null;
    created_at: number;
    can_reply?: boolean;
    reply?: MessageReply | null;
};

export type InternalMemberActor = {
    actor_id: string;
    display_name: string | null;
};

export type InternalMemberGroup = {
    department_id: string;
    actor_ids: string[];
    actors?: InternalMemberActor[];
};

export type InternalPage<T> = {
    items: T[];
    next_cursor: string | null;
};

export type NewInternalConversation = {
    title?: string | null;
    participant_ids: string[];
};

export type InternalRead = {
    conversation_id: string;
    actor_id: string;
    last_read_message_id: string | null;
    updated_at: number;
};

export type InternalLeave = {
    conversation_id: string;
    actor_id: string;
    left: boolean;
};

function base(org: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/internal-conversations`;
}

function conversationPath(org: string, conversationId: string): string {
    return `${base(org)}/${encodeURIComponent(conversationId)}`;
}

function pageQuery(cursor: string | null | undefined, limit: number): string {
    const parameters = new URLSearchParams({ limit: String(limit) });
    if (cursor) parameters.set("cursor", cursor);
    return `?${parameters.toString()}`;
}

export async function listInternalConversations(
    org: string,
    cursor: string | null = null,
): Promise<InternalPage<InternalConversation>> {
    return request<InternalPage<InternalConversation>>(
        `${base(org)}${pageQuery(cursor, INTERNAL_PAGE_LIMIT)}`,
    );
}

export async function createInternalConversation(
    org: string,
    input: NewInternalConversation,
): Promise<InternalConversation> {
    const body: Record<string, unknown> = { participant_ids: input.participant_ids };
    const title = input.title?.trim() ?? "";
    if (title !== "") body["title"] = title;
    return request<InternalConversation>(base(org), {
        method: "POST",
        body: JSON.stringify(body),
    });
}

export async function listInternalMessages(
    org: string,
    conversationId: string,
    cursor: string | null = null,
): Promise<InternalPage<InternalMessage>> {
    return request<InternalPage<InternalMessage>>(
        `${conversationPath(org, conversationId)}/messages${pageQuery(cursor, INTERNAL_PAGE_LIMIT)}`,
    );
}

export async function sendInternalMessage(
    org: string,
    conversationId: string,
    text: string,
    replyToMessageId?: string,
): Promise<InternalMessage> {
    const body: Record<string, unknown> = { text };
    if (replyToMessageId !== undefined && replyToMessageId !== "") {
        body["reply_to_message_id"] = replyToMessageId;
    }
    return request<InternalMessage>(`${conversationPath(org, conversationId)}/messages`, {
        method: "POST",
        body: JSON.stringify(body),
    });
}

export async function markInternalRead(
    org: string,
    conversationId: string,
    lastReadMessageId: string | null = null,
): Promise<InternalRead> {
    const body: Record<string, unknown> = {};
    if (lastReadMessageId !== null) body["last_read_message_id"] = lastReadMessageId;
    return request<InternalRead>(`${conversationPath(org, conversationId)}/read`, {
        method: "POST",
        body: JSON.stringify(body),
    });
}

export async function addInternalParticipants(
    org: string,
    conversationId: string,
    actorIds: string[],
): Promise<InternalConversation> {
    return request<InternalConversation>(`${conversationPath(org, conversationId)}/participants`, {
        method: "POST",
        body: JSON.stringify({ actor_ids: actorIds }),
    });
}

export async function removeInternalParticipant(
    org: string,
    conversationId: string,
    actorId: string,
): Promise<InternalConversation> {
    return request<InternalConversation>(
        `${conversationPath(org, conversationId)}/participants/${encodeURIComponent(actorId)}`,
        { method: "DELETE" },
    );
}

export async function leaveInternalConversation(
    org: string,
    conversationId: string,
): Promise<InternalLeave> {
    return request<InternalLeave>(`${conversationPath(org, conversationId)}/leave`, {
        method: "POST",
    });
}

export async function listOrganizationMembers(
    org: string,
): Promise<InternalMemberGroup[]> {
    const page = await request<InternalPage<InternalMemberGroup>>(
        `/admin/v1/orgs/${encodeURIComponent(org)}/members${pageQuery(null, INTERNAL_PAGE_LIMIT)}`,
    );
    return page.items;
}

export async function listOrganizationActors(org: string): Promise<string[]> {
    const groups = await listOrganizationMembers(org);
    const actors: string[] = [];
    for (const group of groups) {
        for (const actor of group.actor_ids ?? []) {
            if (actor !== "" && !actors.includes(actor)) actors.push(actor);
        }
    }
    return actors;
}
