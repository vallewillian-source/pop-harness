import type { InboxConversation } from "@console/api/inbox";

export type InboxOwnerKind = "human-you" | "human-other" | "ai" | "queue" | "closed";

export function sameActor(left: string, right: string): boolean {
    const bare = (value: string) => (value.startsWith("user:") ? value.slice(5) : value);
    return bare(left) === bare(right);
}

function assigneeIdOf(conversation: InboxConversation): string | null {
    const assignee = conversation.assignee?.id ?? conversation.assignee_id;
    return assignee === undefined || assignee === null || assignee === "" ? null : assignee;
}

export function inboxOwnerKind(
    conversation: InboxConversation,
    actorId: string | null,
): InboxOwnerKind {
    if (conversation.status === "closed") return "closed";
    const type = conversation.owner_type?.toLowerCase();
    if (type === "closed") return "closed";
    if (type === "queue") return "queue";
    if (type === "agent" || type === "ai") return "ai";
    const assignee = assigneeIdOf(conversation);
    if (assignee !== null) {
        return actorId !== null && sameActor(assignee, actorId) ? "human-you" : "human-other";
    }
    if (type === "human") return "human-other";
    if (conversation.status === "transferred") return "queue";
    return "ai";
}

export function isUnread(conversation: InboxConversation): boolean {
    const count = conversation.unread;
    return typeof count === "number" && Number.isFinite(count) && count > 0;
}

export function inboxUnreadCount(
    items: readonly InboxConversation[],
    actorId: string | null,
): number {
    let count = 0;
    for (const item of items) {
        if (!isUnread(item)) continue;
        const owner = inboxOwnerKind(item, actorId);
        if (owner === "human-you" || owner === "queue") count += 1;
    }
    return count;
}

export function unreadConversationMap(
    items: readonly InboxConversation[],
): Record<string, number> {
    const unread: Record<string, number> = {};
    for (const item of items) {
        if (!isUnread(item)) continue;
        const count = item.unread ?? 0;
        if (count > 0) unread[item.id] = Math.trunc(count);
    }
    return unread;
}
