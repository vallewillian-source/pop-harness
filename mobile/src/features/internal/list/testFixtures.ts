import type { InboxConversation } from "@console/api/inbox";
import type { InternalConversation, InternalMessage } from "@console/api/internalChat";

export const NOW = 1_760_000_000_000;

export function conversation(
    overrides: Partial<InternalConversation> & { id: string },
): InternalConversation {
    return {
        org_id: "org_1",
        channel: "internal",
        title: null,
        type: "direct",
        created_by: "user:me",
        participants: [
            { actor_id: "user:me", role: "creator", added_at: NOW },
            { actor_id: "user:leo", role: "member", added_at: NOW + 1 },
        ],
        created_at: NOW,
        updated_at: NOW + 2,
        last_message_at: NOW + 2,
        ...overrides,
    };
}

export function message(overrides: Partial<InternalMessage> & { id: string }): InternalMessage {
    return {
        org_id: "org_1",
        conversation_id: "conv_d",
        channel: "internal",
        author_id: "user:leo",
        author_name: "Leo Mendes",
        text: "Hello",
        created_at: NOW + 1,
        ...overrides,
    };
}

export function personalConversation(
    overrides: Partial<InboxConversation> & { id: string },
): InboxConversation {
    return {
        org_id: "org_1",
        agent_id: "agent_1",
        integration_id: "int_1",
        channel_owner_actor_id: "user:me",
        channel: "whatsapp",
        status: "open",
        external_peer: "5511999990000",
        client_name: "Alex Rivera",
        agent_name: "Bia",
        agent: { id: "agent_1", name: "Bia" },
        summary: null,
        target_department_id: null,
        assignee_id: null,
        version: 1,
        created_at: NOW - 600_000,
        updated_at: NOW,
        last_message_at: NOW,
        last_message: {
            text: "Hello there",
            at: NOW,
            origin: "client",
            author_name: null,
        },
        unread: 0,
        ...overrides,
    };
}
