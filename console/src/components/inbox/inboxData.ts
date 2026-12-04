import { useCallback, useEffect, useMemo, useState } from "react";
import type { Department } from "../../api/structure";
import { listStructure } from "../../api/structure";
import {
    listConversations,
    type InboxConversation,
    type InboxPage,
    type InboxQuery,
} from "../../api/inbox";
import type { TranslationKey } from "../../i18n/catalog";
import type { TranslationParams } from "../../i18n/types";

export const INBOX_PAGE_LIMIT = 40;

export type InboxScope = "mine" | "queue" | "all";

export type InboxFilters = {
    scope: InboxScope;
    channel: string;
    department: string;
    unread: boolean;
    search: string;
};

export const EMPTY_INBOX_FILTERS: InboxFilters = {
    scope: "all",
    channel: "all",
    department: "all",
    unread: false,
    search: "",
};

export const INBOX_CHANNELS: readonly string[] = ["whatsapp", "site", "matrix"];

export type InboxOwnerKind = "human-you" | "human-other" | "ai" | "queue" | "closed";

export function buildInboxQuery(filters: InboxFilters): InboxQuery {
    const query: InboxQuery = { limit: INBOX_PAGE_LIMIT, sort: "recent" };
    if (filters.scope === "mine") query.assignee = "me";
    if (filters.scope === "queue") query.queue = true;
    if (filters.channel !== "all") query.channel = filters.channel;
    if (filters.department !== "all") query.department = filters.department;
    if (filters.unread) query.unread = true;
    const search = filters.search.trim();
    if (search !== "") query.q = search;
    return query;
}

export function hasActiveInboxFilters(filters: InboxFilters): boolean {
    return (
        filters.scope !== "all" ||
        filters.channel !== "all" ||
        filters.department !== "all" ||
        filters.unread ||
        filters.search.trim() !== ""
    );
}

export function ownerKind(
    conversation: InboxConversation,
    actorId: string | null,
): InboxOwnerKind {
    if (conversation.status === "closed") return "closed";
    if (conversation.assignee_id !== null && conversation.assignee_id !== "") {
        return actorId !== null && conversation.assignee_id === actorId
            ? "human-you"
            : "human-other";
    }
    if (conversation.status === "transferred") return "queue";
    return "ai";
}

export function conversationName(conversation: InboxConversation): string {
    const client = conversation.client_name?.trim() ?? "";
    if (client !== "") return client;
    const peer = conversation.external_peer?.trim() ?? "";
    return peer;
}

export function channelKey(channel: string): TranslationKey | null {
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

export function relativeStamp(
    at: number,
    now: number,
    translate: (key: TranslationKey, params?: TranslationParams) => string,
): string {
    const elapsed = Math.max(0, now - at);
    if (elapsed < 60_000) return translate("inbox.relativeNow");
    if (elapsed < 3_600_000) {
        return translate("inbox.relativeMinutes", { count: Math.floor(elapsed / 60_000) });
    }
    if (elapsed < 24 * 3_600_000) {
        return translate("inbox.relativeHours", { count: Math.floor(elapsed / 3_600_000) });
    }
    if (elapsed < 48 * 3_600_000) return translate("inbox.relativeYesterday");
    return translate("inbox.relativeDays", { count: Math.floor(elapsed / 86_400_000) });
}

export type InboxListState = {
    items: InboxConversation[];
    nextCursor: string | null;
};

export type UseInboxConversations = InboxListState & {
    loading: boolean;
    loadingMore: boolean;
    error: unknown;
    reload: () => void;
    loadMore: () => void;
};

export function useInboxConversations(
    orgId: string,
    filters: InboxFilters,
): UseInboxConversations {
    const query = useMemo(() => buildInboxQuery(filters), [filters]);
    const [state, setState] = useState<InboxListState>({ items: [], nextCursor: null });
    const [loading, setLoading] = useState(true);
    const [loadingMore, setLoadingMore] = useState(false);
    const [error, setError] = useState<unknown>(null);
    const [tick, setTick] = useState(0);
    const signature = JSON.stringify(query);

    useEffect(() => {
        let active = true;
        setLoading(true);
        setError(null);
        listConversations(orgId, query)
            .then((page: InboxPage) => {
                if (!active) return;
                setState({ items: page.items, nextCursor: page.next_cursor });
                setLoading(false);
            })
            .catch((failure: unknown) => {
                if (!active) return;
                setState({ items: [], nextCursor: null });
                setError(failure);
                setLoading(false);
            });
        return () => {
            active = false;
        };
    }, [orgId, signature, tick]);

    const reload = useCallback(() => {
        setTick((value) => value + 1);
    }, []);

    const loadMore = useCallback(() => {
        if (state.nextCursor === null || loadingMore) return;
        setLoadingMore(true);
        listConversations(orgId, { ...query, cursor: state.nextCursor })
            .then((page: InboxPage) => {
                setState((previous) => ({
                    items: [...previous.items, ...page.items],
                    nextCursor: page.next_cursor,
                }));
                setError(null);
            })
            .catch((failure: unknown) => {
                setError(failure);
            })
            .finally(() => {
                setLoadingMore(false);
            });
    }, [orgId, query, state.nextCursor, loadingMore]);

    return {
        items: state.items,
        nextCursor: state.nextCursor,
        loading,
        loadingMore,
        error,
        reload,
        loadMore,
    };
}

export function useInboxDepartments(orgId: string): Department[] {
    const [departments, setDepartments] = useState<Department[]>([]);

    useEffect(() => {
        let active = true;
        listStructure("department", orgId)
            .then((items) => {
                if (!active) return;
                setDepartments(items.filter((item) => item.status !== "archived"));
            })
            .catch(() => {
                if (!active) return;
                setDepartments([]);
            });
        return () => {
            active = false;
        };
    }, [orgId]);

    return departments;
}
