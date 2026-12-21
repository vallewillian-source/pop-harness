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
