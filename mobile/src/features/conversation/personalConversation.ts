import type { InboxConversation } from "@console/api/inbox";
import {
    conversationAbilities,
    type ConversationAbilities,
} from "@console/components/inbox/conversationData";
import type { SessionRole } from "@console/session/access";

type ConversationPersonalFlag = {
    personal?: unknown;
};

export function isPersonalConversation(
    conversation: InboxConversation | null | undefined,
): boolean {
    if (conversation === null || conversation === undefined) return false;
    if ((conversation as InboxConversation & ConversationPersonalFlag).personal === true) {
        return true;
    }
    const owner = conversation.channel_owner_actor_id;
    return typeof owner === "string" && owner.trim() !== "";
}

export function conversationAbilitiesFor(
    role: SessionRole | null,
    canWrite: boolean,
    agentId: string | null | undefined,
    personal: boolean,
): ConversationAbilities {
    const abilities = conversationAbilities(role, canWrite, agentId);
    if (!personal) return abilities;
    return {
        ...abilities,
        canTakeover: false,
        canHandback: false,
        canAssignSelf: false,
        canAssignOthers: false,
    };
}
