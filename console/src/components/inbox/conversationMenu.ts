import type { InboxConversation } from "../../api/inbox";
import type { TranslationKey } from "../../i18n/catalog";
import type { ConversationAbilities } from "./conversationData";
import { ownerKind } from "./inboxData";

export type ConversationMenuActionId =
    | "takeover"
    | "handback"
    | "assign"
    | "unassign"
    | "close"
    | "reopen";

export type ConversationMenuAction = {
    id: ConversationMenuActionId;
    labelKey: TranslationKey;
    danger?: boolean;
};

const LABELS: Record<ConversationMenuActionId, TranslationKey> = {
    takeover: "conversation.takeover",
    handback: "conversation.handback",
    assign: "conversation.assign",
    unassign: "inbox.contextUnassign",
    close: "conversation.close",
    reopen: "conversation.reopen",
};

export function conversationMenuActions(
    conversation: InboxConversation,
    abilities: ConversationAbilities,
    actorId: string | null,
): ConversationMenuAction[] {
    const owner = ownerKind(conversation, actorId);
    const closed = owner === "closed";
    const personal = conversation.personal === true;
    const actions: ConversationMenuActionId[] = [];
    if (!closed) {
        if (!personal && abilities.canTakeover && (owner === "ai" || owner === "queue")) {
            actions.push("takeover");
        }
        if (
            !personal &&
            abilities.canHandback &&
            conversation.agent_id !== null &&
            (owner === "human-you" || owner === "human-other" || owner === "queue")
        ) {
            actions.push("handback");
        }
        if (!personal && (abilities.canAssignSelf || abilities.canAssignOthers)) {
            actions.push("assign");
        }
        if (!personal && abilities.canAssignSelf && owner === "human-you") {
            actions.push("unassign");
        }
        if (abilities.canClose) {
            actions.push("close");
        }
    } else if (abilities.canReopen) {
        actions.push("reopen");
    }
    return actions.map((id) => ({
        id,
        labelKey: LABELS[id],
        danger: id === "close" || undefined,
    }));
}
