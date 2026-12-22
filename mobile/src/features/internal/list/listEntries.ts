import type { InboxConversation } from "@console/api/inbox";
import type { InternalConversation } from "@console/api/internalChat";
import {
    actorLabel,
    isGroup,
    lastActivityAt,
    type InternalNames,
} from "@console/components/internal/internalData";
import { formatPhone } from "@console/i18n/format";
import {
    conversationName,
    conversationTimestamp,
    sameActor,
    type OrgPerson,
} from "../../inbox/inboxData";

export type InternalTab = "all" | "unread" | "direct" | "group";

export const INTERNAL_TABS: readonly InternalTab[] = ["all", "unread", "direct", "group"];

export type InternalListEntry =
    | {
          kind: "internal";
          key: string;
          conversation: InternalConversation;
          at: number;
      }
    | {
          kind: "personal";
          key: string;
          conversation: InboxConversation;
          at: number;
      };

export function internalEntryKey(conversationId: string): string {
    return `internal:${conversationId}`;
}

export function personalEntryKey(conversationId: string): string {
    return `personal:${conversationId}`;
}

export function mergeListEntries(
    internal: readonly InternalConversation[],
    personal: readonly InboxConversation[],
): InternalListEntry[] {
    const entries: InternalListEntry[] = [
        ...internal.map((conversation) => ({
            kind: "internal" as const,
            key: internalEntryKey(conversation.id),
            conversation,
            at: lastActivityAt(conversation),
        })),
        ...personal.map((conversation) => ({
            kind: "personal" as const,
            key: personalEntryKey(conversation.id),
            conversation,
            at: conversationTimestamp(conversation),
        })),
    ];
    return entries.sort((left, right) => {
        if (left.at !== right.at) return right.at - left.at;
        const leftId = left.conversation.id;
        const rightId = right.conversation.id;
        return leftId < rightId ? -1 : leftId > rightId ? 1 : 0;
    });
}

export function matchesInternalSearch(
    conversation: InternalConversation,
    query: string,
    titleOf: (conversation: InternalConversation) => string,
    names: InternalNames,
): boolean {
    const needle = query.trim().toLowerCase();
    if (needle === "") return true;
    if (titleOf(conversation).toLowerCase().includes(needle)) return true;
    return conversation.participants.some((participant) =>
        actorLabel(participant.actor_id, names).toLowerCase().includes(needle),
    );
}

export function matchesPersonalSearch(
    conversation: InboxConversation,
    query: string,
): boolean {
    const needle = query.trim().toLowerCase();
    if (needle === "") return true;
    const name = conversationName(conversation).toLowerCase();
    if (name.includes(needle)) return true;
    const peer = conversation.external_peer?.trim() ?? "";
    if (peer.toLowerCase().includes(needle)) return true;
    const formatted = formatPhone(peer).toLowerCase();
    if (formatted.includes(needle)) return true;
    const digits = needle.replace(/\D/g, "");
    if (digits === "") return false;
    const peerDigits = peer.replace(/\D/g, "");
    return peerDigits.includes(digits);
}

export function filterEntriesBySearch(
    entries: readonly InternalListEntry[],
    query: string,
    titleOf: (conversation: InternalConversation) => string,
    names: InternalNames,
): InternalListEntry[] {
    return entries.filter((entry) =>
        entry.kind === "internal"
            ? matchesInternalSearch(entry.conversation, query, titleOf, names)
            : matchesPersonalSearch(entry.conversation, query),
    );
}

export function entryUnread(
    entry: InternalListEntry,
    internalUnread: Readonly<Record<string, number>>,
): number {
    return entry.kind === "internal"
        ? (internalUnread[entry.conversation.id] ?? 0)
        : (entry.conversation.unread ?? 0);
}

export function entryInTab(
    entry: InternalListEntry,
    tab: InternalTab,
    internalUnread: Readonly<Record<string, number>>,
): boolean {
    switch (tab) {
        case "all":
            return true;
        case "unread":
            return entryUnread(entry, internalUnread) > 0;
        case "direct":
            return entry.kind === "internal" && !isGroup(entry.conversation);
        case "group":
            return entry.kind === "internal" && isGroup(entry.conversation);
    }
}

export function filterEntriesByTab(
    entries: readonly InternalListEntry[],
    tab: InternalTab,
    internalUnread: Readonly<Record<string, number>>,
): InternalListEntry[] {
    return entries.filter((entry) => entryInTab(entry, tab, internalUnread));
}

export function entryCounts(
    entries: readonly InternalListEntry[],
    internalUnread: Readonly<Record<string, number>>,
): Record<InternalTab, number> {
    const counts: Record<InternalTab, number> = {
        all: 0,
        unread: 0,
        direct: 0,
        group: 0,
    };
    for (const entry of entries) {
        for (const tab of INTERNAL_TABS) {
            if (entryInTab(entry, tab, internalUnread)) counts[tab] += 1;
        }
    }
    return counts;
}

export function personalOwnerName(
    conversation: InboxConversation,
    selfId: string | null,
    selfName: string,
    names: InternalNames,
    people: readonly OrgPerson[],
): string {
    const ownerActorId = conversation.channel_owner_actor_id?.trim() ?? "";
    if (ownerActorId === "") return "";
    if (selfId !== null && sameActor(ownerActorId, selfId)) {
        const ownName = selfName.trim();
        if (ownName !== "") return ownName;
    }
    const knownName = names[ownerActorId]?.trim() ?? "";
    if (knownName !== "") return knownName;
    const person =
        people.find((entry) => entry.actorId === ownerActorId) ??
        people.find((entry) => sameActor(entry.actorId, ownerActorId));
    return person?.name?.trim() ?? "";
}

export function personalRoute(orgId: string, conversationId: string): string {
    return `/orgs/${encodeURIComponent(orgId)}/internal/line/${encodeURIComponent(
        conversationId,
    )}`;
}
