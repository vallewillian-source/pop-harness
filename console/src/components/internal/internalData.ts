import {
    ORG_EVENT_MESSAGE_CREATED,
    type OrgEvent,
} from "../../api/events";
import type {
    InternalConversation,
    InternalLastMessage,
    InternalMemberGroup,
    InternalMessage,
    InternalParticipant,
} from "../../api/internalChat";

export const SHORT_ACTOR_CHARS = 8;

export type InternalNames = Record<string, string>;

export type InternalPreview = {
    author: string | null;
    authorName?: string | null;
    text: string | null;
    media?: InternalLastMessage["media"];
    createdAt?: number;
};

export type InternalSystemEvent = {
    key: string;
    at: number;
    kind: "added" | "removed" | "left";
    actorId: string;
    memberId: string;
};

export type ParticipantChange = {
    actorId: string;
    added: string[];
    removed: string[];
    left: string[];
};

export function shortActorId(actorId: string): string {
    const trimmed = actorId.trim();
    if (trimmed === "") return "?";
    const body = trimmed.startsWith("user:") ? trimmed.slice("user:".length) : trimmed;
    if (body === "") return "?";
    if (body.length <= SHORT_ACTOR_CHARS + 2) return body;
    return `${body.slice(0, SHORT_ACTOR_CHARS)}…`;
}

export function actorLabel(actorId: string, names: InternalNames): string {
    const known = names[actorId]?.trim() ?? "";
    return known === "" ? shortActorId(actorId) : known;
}

export function actorIdForUserId(userId: string): string {
    const trimmed = userId.trim();
    if (trimmed === "") return "";
    return trimmed.startsWith("user:") ? trimmed : `user:${trimmed}`;
}

export function participantLabel(
    participant: InternalParticipant,
    names: InternalNames,
): string {
    const own = participant.display_name?.trim() ?? "";
    return own === "" ? actorLabel(participant.actor_id, names) : own;
}

function storeName(names: InternalNames, actorId: string, value: string | null | undefined): void {
    const id = actorId.trim();
    const name = value?.trim() ?? "";
    if (id === "" || name === "") return;
    names[id] = name;
}

export function namesFromMembers(groups: readonly InternalMemberGroup[]): InternalNames {
    const names: InternalNames = {};
    for (const group of groups) {
        for (const actor of group.actors ?? []) {
            storeName(names, actor.actor_id, actor.display_name);
        }
    }
    return names;
}

export function namesFromConversations(
    conversations: readonly InternalConversation[],
): InternalNames {
    const names: InternalNames = {};
    for (const conversation of conversations) {
        for (const participant of conversation.participants) {
            storeName(names, participant.actor_id, participant.display_name);
        }
    }
    for (const conversation of conversations) {
        const last = conversation.last_message;
        if (last === undefined || last === null) continue;
        if (names[last.author_id] !== undefined) continue;
        storeName(names, last.author_id, last.author_name);
    }
    return names;
}

export function isGroup(conversation: InternalConversation): boolean {
    return conversation.type === "group" || conversation.participants.length > 2;
}

export function participantIds(conversation: InternalConversation): string[] {
    return conversation.participants.map((participant) => participant.actor_id);
}

export function otherParticipantId(
    conversation: InternalConversation,
    selfId: string | null,
): string | null {
    const ids = participantIds(conversation);
    if (selfId !== null) {
        const other = ids.find((id) => id !== selfId);
        return other ?? null;
    }
    return ids.length === 1 ? (ids[0] ?? null) : null;
}

export function conversationTitle(
    conversation: InternalConversation,
    names: InternalNames,
    selfId: string | null,
    groupFallback: string,
): string {
    if (isGroup(conversation)) {
        const title = conversation.title?.trim() ?? "";
        return title === "" ? groupFallback : title;
    }
    const other = otherParticipantId(conversation, selfId);
    if (other !== null) return actorLabel(other, names);
    const first = conversation.participants[0];
    return first === undefined ? "?" : actorLabel(first.actor_id, names);
}

export function participantSummaryIds(
    conversation: InternalConversation,
    selfId: string | null,
    limit = 3,
): string[] {
    const ordered = [...conversation.participants].sort((left, right) => {
        if (left.actor_id === selfId) return -1;
        if (right.actor_id === selfId) return 1;
        return left.added_at - right.added_at;
    });
    return ordered.slice(0, limit).map((participant) => participant.actor_id);
}

export function lastActivityAt(conversation: InternalConversation): number {
    return conversation.last_message_at ?? conversation.updated_at;
}

export function mergeMessages(
    current: readonly InternalMessage[],
    incoming: readonly InternalMessage[],
): InternalMessage[] {
    const byId = new Map<string, InternalMessage>();
    for (const message of current) byId.set(message.id, message);
    for (const message of incoming) byId.set(message.id, message);
    return [...byId.values()].sort((left, right) => {
        if (left.created_at !== right.created_at) return left.created_at - right.created_at;
        return left.id < right.id ? -1 : left.id > right.id ? 1 : 0;
    });
}

export function namesFromMessages(
    current: InternalNames,
    messages: readonly InternalMessage[],
): InternalNames {
    let next = current;
    for (const message of messages) {
        const author = message.author_id;
        const name = message.author_name?.trim() ?? "";
        if (author === null || name === "") continue;
        if (next[author] === name) continue;
        if (next === current) next = { ...current };
        next[author] = name;
    }
    return next;
}

export function previewFromMessages(
    messages: readonly InternalMessage[],
): InternalPreview | null {
    const last = messages[messages.length - 1];
    if (last === undefined) return null;
    return {
        author: last.author_id,
        authorName: last.author_name,
        text: last.text,
        createdAt: last.created_at,
    };
}

export function previewsFromConversations(
    conversations: readonly InternalConversation[],
): Record<string, InternalPreview> {
    const previews: Record<string, InternalPreview> = {};
    for (const conversation of conversations) {
        const last = conversation.last_message;
        if (last === null || last === undefined) continue;
        previews[conversation.id] = {
            author: last.author_id,
            authorName: last.author_name,
            text: last.text,
            ...(last.media === null || last.media === undefined ? {} : { media: last.media }),
            createdAt: last.created_at,
        };
    }
    return previews;
}

export function mergePreviews(
    list: Record<string, InternalPreview>,
    thread: Record<string, InternalPreview>,
): Record<string, InternalPreview> {
    const merged = { ...list };
    for (const [id, preview] of Object.entries(thread)) {
        const known = merged[id];
        if (known === undefined || (preview.createdAt ?? 0) >= (known.createdAt ?? 0)) {
            merged[id] = preview;
        }
    }
    return merged;
}

export function unreadFromList(
    conversations: readonly InternalConversation[],
    openId: string | null,
): Record<string, number> {
    const unread: Record<string, number> = {};
    for (const conversation of conversations) {
        const count = conversation.unread;
        if (typeof count !== "number" || !Number.isFinite(count)) continue;
        const total = Math.max(0, Math.trunc(count));
        if (total === 0 || conversation.id === openId) continue;
        unread[conversation.id] = total;
    }
    return unread;
}

export function isInternalEvent(event: OrgEvent): boolean {
    return event.data["channel"] === "internal";
}

export function isOwnInternalMessage(event: OrgEvent, selfId: string | null): boolean {
    if (selfId === null) return false;
    return event.data["author_id"] === selfId;
}

export function unreadAfterInternalMessage(
    unread: Record<string, number>,
    event: OrgEvent,
    openId: string | null,
    selfId: string | null,
): Record<string, number> {
    if (event.kind !== ORG_EVENT_MESSAGE_CREATED || !isInternalEvent(event)) return unread;
    const conversation = event.conversationId;
    if (conversation === null || conversation === openId) return unread;
    if (isOwnInternalMessage(event, selfId)) return unread;
    return { ...unread, [conversation]: (unread[conversation] ?? 0) + 1 };
}

export function participantChange(
    previous: readonly string[],
    data: Record<string, unknown>,
): ParticipantChange | null {
    const raw = data["participants"];
    if (!Array.isArray(raw)) return null;
    const next = raw.filter((value): value is string => typeof value === "string");
    const actor = typeof data["actor_id"] === "string" ? data["actor_id"] : "";
    const removedId = typeof data["removed_id"] === "string" ? data["removed_id"] : null;
    const added = next.filter((id) => !previous.includes(id));
    const removed = previous.filter((id) => !next.includes(id));
    const left = removedId === null ? removed.filter((id) => id === actor) : [];
    if (added.length === 0 && removed.length === 0) return null;
    return { actorId: actor, added, removed, left };
}

export function systemEventsFor(
    change: ParticipantChange,
    at: number,
    seed: string,
): InternalSystemEvent[] {
    const events: InternalSystemEvent[] = [];
    change.added.forEach((memberId, index) => {
        events.push({
            key: `${seed}:added:${memberId}:${index}`,
            at,
            kind: "added",
            actorId: change.actorId,
            memberId,
        });
    });
    change.removed.forEach((memberId, index) => {
        events.push({
            key: `${seed}:removed:${memberId}:${index}`,
            at,
            kind: change.left.includes(memberId) ? "left" : "removed",
            actorId: change.actorId,
            memberId,
        });
    });
    return events;
}
