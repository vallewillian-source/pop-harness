import type { InboxConversation } from "@console/api/inbox";
import { formatPhone } from "@console/i18n/format";

export type ConversationOwner = "human" | "ai" | "queue" | "closed";

export function conversationDisplayName(conversation: InboxConversation): string {
    const client = conversation.client_name?.trim() ?? "";
    if (client !== "") return client;
    return formatPhone(conversation.external_peer);
}

export function channelLabelKey(channel: string): string | null {
    switch (channel) {
        case "whatsapp":
            return "inbox.channelWhatsapp";
        case "site":
            return "inbox.channelSite";
        case "matrix":
            return "inbox.channelMatrix";
        default:
            return null;
    }
}

export function ownerStatusKey(owner: ConversationOwner): string {
    switch (owner) {
        case "queue":
            return "inbox.statusQueued";
        case "human":
            return "inbox.statusAssigned";
        case "ai":
            return "inbox.statusWithAgent";
        case "closed":
            return "inbox.statusClosed";
    }
}
