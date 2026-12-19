import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { Department } from "../../api/structure";
import { listStructure } from "../../api/structure";
import { listOrgIntegrations, type Integration } from "../../api/integrations";
import { personNameFallback } from "../../api/people";
import type { Person } from "../../extensions/registry";
import { usePeople } from "../../hooks/usePeople";
import { isWhatsappKind, whatsappPhone } from "../channels/channelData";
import {
    listConversations,
    patchAgentAvatars,
    patchConversationAvatars,
    type ConversationAvatarKind,
    type InboxConversation,
    type InboxCounts,
    type InboxPage,
    type InboxQuery,
} from "../../api/inbox";
import {
    ORG_EVENT_MESSAGE_CREATED,
    ORG_EVENT_READ_UPDATED,
    type OrgEvent,
} from "../../api/events";
import type { TranslationKey } from "../../i18n/catalog";
import { formatPhone } from "../../i18n/format";
import type { TranslationParams } from "../../i18n/types";

export const INBOX_PAGE_LIMIT = 40;

export type InboxScope = "all" | "queue" | "mine" | "ai" | "closed";

export type InboxStatus = "all" | "open" | "transferred" | "closed";

export type InboxFilters = {
    scope: InboxScope;
    channel: string;
    department: string;
    status: InboxStatus;
    unread: boolean;
    search: string;
};

export const EMPTY_INBOX_FILTERS: InboxFilters = {
    scope: "all",
    channel: "all",
    department: "all",
    status: "all",
    unread: false,
    search: "",
};

export const INBOX_CHANNELS: readonly string[] = ["whatsapp", "site", "matrix"];

export type InboxOwnerKind = "human-you" | "human-other" | "ai" | "queue" | "closed";

export function buildInboxQuery(filters: InboxFilters): InboxQuery {
    const query: InboxQuery = { limit: INBOX_PAGE_LIMIT, sort: "recent" };
    if (filters.scope === "mine") query.assignee = "me";
    if (filters.scope === "queue") query.queue = true;
    if (filters.scope === "ai") {
        query.status = "open";
        query.unassigned = true;
    }
    if (filters.scope === "closed") query.status = "closed";
    if (filters.status !== "all") query.status = filters.status;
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
        filters.status !== "all" ||
        filters.unread ||
        filters.search.trim() !== ""
    );
}

export function hasPopoverFilters(filters: InboxFilters): boolean {
    return (
        filters.channel !== "all" ||
        filters.department !== "all" ||
        filters.status !== "all" ||
        filters.unread
    );
}

function assigneeIdOf(conversation: InboxConversation): string | null {
    const assignee = conversation.assignee?.id ?? conversation.assignee_id;
    return assignee === undefined || assignee === null || assignee === "" ? null : assignee;
}

export function sameActor(left: string, right: string): boolean {
    const bare = (value: string) => (value.startsWith("user:") ? value.slice(5) : value);
    return bare(left) === bare(right);
}

export type MemberLineOwner = {
    actorId: string;
    name: string;
};

export function memberLineOwnerId(conversation: InboxConversation): string | null {
    if (conversation.agent_id !== null) return null;
    const raw = conversation.channel_owner_actor_id;
    if (typeof raw !== "string") return null;
    const trimmed = raw.trim();
    return trimmed === "" ? null : trimmed;
}

export function memberLineOwner(
    conversation: InboxConversation,
    people: readonly Person[],
): MemberLineOwner | null {
    const actorId = memberLineOwnerId(conversation);
    if (actorId === null) return null;
    const person =
        people.find((entry) => entry.actorId === actorId) ??
        people.find((entry) => sameActor(entry.actorId, actorId));
    const name = person?.name?.trim() ?? "";
    return { actorId, name: name === "" ? personNameFallback(actorId) : name };
}

export function useMemberLineOwner(
    conversation: InboxConversation | null,
): MemberLineOwner | null {
    const actorId = conversation === null ? null : memberLineOwnerId(conversation);
    const orgId = actorId === null ? null : (conversation?.org_id ?? null);
    const { people } = usePeople(orgId);
    if (conversation === null || actorId === null) return null;
    return memberLineOwner(conversation, people);
}

export function ownerKind(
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

export type WhatsappNumberMap = ReadonlyMap<string, string>;

export function whatsappNumberMap(integrations: Integration[]): Map<string, string> {
    const numbers = new Map<string, string>();
    for (const item of integrations) {
        if (!isWhatsappKind(item.kind)) continue;
        const phone = formatPhone(whatsappPhone(item));
        if (phone !== "") numbers.set(item.id, phone);
    }
    return numbers;
}

export function hasMultipleWhatsappNumbers(numbers: WhatsappNumberMap): boolean {
    return new Set(numbers.values()).size >= 2;
}

export function viaNumberFor(
    conversation: InboxConversation,
    numbers: WhatsappNumberMap,
): string | undefined {
    if (!hasMultipleWhatsappNumbers(numbers)) return undefined;
    const integrationId = conversation.integration_id;
    if (typeof integrationId !== "string" || integrationId === "") return undefined;
    return numbers.get(integrationId);
}

const CONFIG_REFRESH_INTERVAL_MS = 30_000;

type ResourceEntry<T> = {
    value: T | null;
    hydrated: boolean;
    fetchedAt: number;
    pending: Promise<void> | null;
    listeners: Set<() => void>;
    requested: Set<string>;
};

function createResourceEntry<T>(): ResourceEntry<T> {
    return {
        value: null,
        hydrated: false,
        fetchedAt: 0,
        pending: null,
        listeners: new Set(),
        requested: new Set(),
    };
}

const departmentResources = new Map<string, ResourceEntry<Department[]>>();
const numberResources = new Map<string, ResourceEntry<Map<string, string>>>();
const departmentReferences = new Map<string, Map<string, number>>();
const numberReferences = new Map<string, Map<string, number>>();

function notifyResource<T>(entry: ResourceEntry<T>): void {
    for (const listener of entry.listeners) listener();
}

function addReferenceCounts(
    registry: Map<string, Map<string, number>>,
    orgId: string,
    ids: readonly string[],
): () => void {
    const unique = Array.from(new Set(ids.filter((id) => id !== "")));
    if (unique.length === 0) return () => undefined;
    let counts = registry.get(orgId);
    if (counts === undefined) {
        counts = new Map<string, number>();
        registry.set(orgId, counts);
    }
    const added: string[] = [];
    for (const id of unique) {
        const current = counts.get(id) ?? 0;
        counts.set(id, current + 1);
        if (current === 0) added.push(id);
    }
    return () => {
        const active = registry.get(orgId);
        if (active === undefined) return;
        for (const id of added) {
            const current = active.get(id) ?? 0;
            if (current <= 1) active.delete(id);
            else active.set(id, current - 1);
        }
        if (active.size === 0) registry.delete(orgId);
    };
}

function referencedIds(registry: Map<string, Map<string, number>>, orgId: string): string[] {
    const counts = registry.get(orgId);
    return counts === undefined ? [] : Array.from(counts.keys());
}

function fetchDepartments(orgId: string, entry: ResourceEntry<Department[]>): Promise<void> {
    if (entry.pending !== null) return entry.pending;
    const startedAt = Date.now();
    let pending: Promise<void> | null = null;
    pending = listStructure("department", orgId)
        .then((items) => {
            if (entry.pending !== pending) return;
            entry.value = items.filter((item) => item.status !== "archived");
            entry.hydrated = true;
            entry.fetchedAt = startedAt;
        })
        .catch(() => {
            if (entry.pending !== pending) return;
            if (entry.value === null) entry.value = [];
            entry.fetchedAt = startedAt;
        })
        .finally(() => {
            if (entry.pending !== pending) return;
            entry.pending = null;
            if (entry.listeners.size === 0) return;
            checkMissingDepartments(orgId, entry);
            notifyResource(entry);
        });
    entry.pending = pending;
    return pending;
}

function fetchNumbers(orgId: string, entry: ResourceEntry<Map<string, string>>): Promise<void> {
    if (entry.pending !== null) return entry.pending;
    const startedAt = Date.now();
    let pending: Promise<void> | null = null;
    pending = listOrgIntegrations(orgId)
        .then((items) => {
            if (entry.pending !== pending) return;
            entry.value = whatsappNumberMap(items);
            entry.hydrated = true;
            entry.fetchedAt = startedAt;
        })
        .catch(() => {
            if (entry.pending !== pending) return;
            if (entry.value === null) entry.value = new Map();
            entry.fetchedAt = startedAt;
        })
        .finally(() => {
            if (entry.pending !== pending) return;
            entry.pending = null;
            if (entry.listeners.size === 0) return;
            checkMissingNumbers(orgId, entry);
            notifyResource(entry);
        });
    entry.pending = pending;
    return pending;
}

function checkMissingDepartments(orgId: string, entry: ResourceEntry<Department[]>): void {
    if (entry.value === null || !entry.hydrated || entry.pending !== null) return;
    const known = new Set(entry.value.map((item) => item.id));
    const refs = new Set(referencedIds(departmentReferences, orgId));
    for (const id of Array.from(entry.requested)) {
        if (!refs.has(id) || known.has(id)) entry.requested.delete(id);
    }
    if (entry.listeners.size === 0) return;
    const missing = Array.from(refs).filter((id) => !known.has(id) && !entry.requested.has(id));
    if (missing.length === 0) return;
    for (const id of missing) entry.requested.add(id);
    void fetchDepartments(orgId, entry);
}

function checkMissingNumbers(orgId: string, entry: ResourceEntry<Map<string, string>>): void {
    if (entry.value === null || !entry.hydrated || entry.pending !== null) return;
    const refs = new Set(referencedIds(numberReferences, orgId));
    for (const id of Array.from(entry.requested)) {
        if (!refs.has(id) || entry.value.has(id)) entry.requested.delete(id);
    }
    if (entry.listeners.size === 0) return;
    const missing = Array.from(refs).filter(
        (id) => !entry.value!.has(id) && !entry.requested.has(id),
    );
    if (missing.length === 0) return;
    for (const id of missing) entry.requested.add(id);
    void fetchNumbers(orgId, entry);
}

function addDepartmentReferences(orgId: string, ids: readonly string[]): () => void {
    const release = addReferenceCounts(departmentReferences, orgId, ids);
    const entry = departmentResources.get(orgId);
    if (entry !== undefined) checkMissingDepartments(orgId, entry);
    return release;
}

function addNumberReferences(orgId: string, ids: readonly string[]): () => void {
    const release = addReferenceCounts(numberReferences, orgId, ids);
    const entry = numberResources.get(orgId);
    if (entry !== undefined) checkMissingNumbers(orgId, entry);
    return release;
}

function updateResourceOnFocus<T>(
    orgId: string,
    entry: ResourceEntry<T>,
    fetch: (orgId: string, entry: ResourceEntry<T>) => Promise<void>,
): void {
    if (entry.pending !== null) return;
    if (Date.now() - entry.fetchedAt < CONFIG_REFRESH_INTERVAL_MS) return;
    void fetch(orgId, entry);
}

export function useInboxWhatsappNumbers(orgId: string): WhatsappNumberMap {
    const [numbers, setNumbers] = useState<Map<string, string>>(
        () => numberResources.get(orgId)?.value ?? new Map(),
    );
    useEffect(() => {
        const existing = numberResources.get(orgId);
        const entry = existing ?? createResourceEntry<Map<string, string>>();
        if (existing === undefined) numberResources.set(orgId, entry);
        const listener = () => setNumbers(entry.value ?? new Map());
        entry.listeners.add(listener);
        listener();
        if (entry.value === null && entry.pending === null) void fetchNumbers(orgId, entry);
        const onFocus = () => updateResourceOnFocus(orgId, entry, fetchNumbers);
        const onVisibility = () => {
            if (document.visibilityState === "visible") onFocus();
        };
        window.addEventListener("focus", onFocus);
        document.addEventListener("visibilitychange", onVisibility);
        return () => {
            entry.listeners.delete(listener);
            window.removeEventListener("focus", onFocus);
            document.removeEventListener("visibilitychange", onVisibility);
            if (entry.listeners.size === 0) numberResources.delete(orgId);
        };
    }, [orgId]);
    return numbers;
}

export function conversationName(conversation: InboxConversation): string {
    const client = conversation.client_name?.trim() ?? "";
    if (client !== "") return client;
    return formatPhone(conversation.external_peer);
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

export function conversationTimestamp(conversation: InboxConversation): number {
    return (
        conversation.last_message?.at ??
        conversation.last_message_at ??
        conversation.updated_at
    );
}

export function waitingSince(conversation: InboxConversation): number {
    return conversation.transferred_at ?? conversationTimestamp(conversation);
}

export function waitingMinutes(conversation: InboxConversation, now: number): number | null {
    const since = waitingSince(conversation);
    if (!Number.isFinite(since)) return null;
    return Math.max(1, Math.floor(Math.max(0, now - since) / 60_000));
}

export function isToday(at: number, now: number): boolean {
    if (!Number.isFinite(at)) return false;
    return new Date(at).toDateString() === new Date(now).toDateString();
}

export type InboxGroups = {
    queue: InboxConversation[];
    mine: InboxConversation[];
    active: InboxConversation[];
    closedToday: InboxConversation[];
};

export function partitionInbox(
    items: InboxConversation[],
    actorId: string | null,
    now: number,
): InboxGroups {
    const queue: InboxConversation[] = [];
    const mine: InboxConversation[] = [];
    const active: InboxConversation[] = [];
    const closedToday: InboxConversation[] = [];
    for (const item of items) {
        const owner = ownerKind(item, actorId);
        if (owner === "closed") {
            if (isToday(conversationTimestamp(item), now)) closedToday.push(item);
            continue;
        }
        if (owner === "queue") queue.push(item);
        else if (owner === "human-you") mine.push(item);
        else active.push(item);
    }
    const recent = (left: InboxConversation, right: InboxConversation) =>
        conversationTimestamp(right) - conversationTimestamp(left);
    queue.sort((left, right) => waitingSince(left) - waitingSince(right));
    mine.sort(recent);
    active.sort(recent);
    closedToday.sort(
        (left, right) => conversationTimestamp(right) - conversationTimestamp(left),
    );
    return { queue, mine, active, closedToday };
}

export function inboxCounts(
    items: InboxConversation[],
    actorId: string | null,
    incoming?: InboxCounts,
): InboxCounts {
    if (incoming !== undefined) return incoming;
    let queue = 0;
    let mine = 0;
    let ai = 0;
    let unread = 0;
    let closed = 0;
    for (const item of items) {
        const owner = ownerKind(item, actorId);
        if (owner === "queue") queue += 1;
        if (owner === "human-you") mine += 1;
        if (owner === "ai") ai += 1;
        if (owner === "closed") closed += 1;
        if ((item.unread ?? 0) > 0) unread += 1;
    }
    return { all: items.length, queue, mine, ai, unread, closed };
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

export function compactStamp(
    at: number,
    now: number,
    translate: (key: TranslationKey, params?: TranslationParams) => string,
): string {
    const elapsed = Math.max(0, now - at);
    if (elapsed < 60_000) return translate("inbox.relativeNow");
    if (elapsed >= 24 * 3_600_000 && elapsed < 48 * 3_600_000) {
        return translate("inbox.relativeYesterday");
    }
    return compactDuration(Math.floor(elapsed / 60_000), translate);
}

export function compactDuration(
    minutes: number,
    translate: (key: TranslationKey, params?: TranslationParams) => string,
): string {
    if (minutes < 60) return translate("inbox.durationMinutes", { count: minutes });
    if (minutes < 24 * 60) {
        return translate("inbox.durationHours", { count: Math.floor(minutes / 60) });
    }
    return translate("inbox.durationDays", { count: Math.floor(minutes / (24 * 60)) });
}

export type InboxListState = {
    items: InboxConversation[];
    counts: InboxCounts | null;
    nextCursor: string | null;
};

export function applyInboxEvent(
    state: InboxListState,
    event: OrgEvent,
    actorId: string | null,
): InboxListState {
    const conversationId = event.conversationId;
    if (conversationId === null) return state;
    let delta = 0;
    let makeUnread: ((current: number) => number) | null = null;
    if (event.kind === ORG_EVENT_MESSAGE_CREATED) {
        if (event.data["direction"] !== "in") return state;
        delta = 1;
        makeUnread = (current) => current + 1;
    } else if (event.kind === ORG_EVENT_READ_UPDATED) {
        const reader = event.data["actor_id"];
        if (actorId !== null && typeof reader === "string" && !sameActor(reader, actorId)) {
            return state;
        }
        makeUnread = () => 0;
    } else {
        return state;
    }
    let changed = false;
    const items = state.items.map((item) => {
        if (item.id !== conversationId) return item;
        const current = item.unread ?? 0;
        const next = makeUnread !== null ? makeUnread(current) : current;
        if (next === current) return item;
        changed = true;
        delta = (next > 0 ? 1 : 0) - (current > 0 ? 1 : 0);
        return { ...item, unread: next };
    });
    if (!changed) return state;
    const counts =
        state.counts === null
            ? null
            : { ...state.counts, unread: Math.max(0, state.counts.unread + delta) };
    return { ...state, items, counts };
}

export type UseInboxConversations = InboxListState & {
    loading: boolean;
    loadingMore: boolean;
    error: unknown;
    reload: () => void;
    refresh: () => void;
    loadMore: () => void;
    applyEvent: (event: OrgEvent, actorId: string | null) => void;
    applyAvatar: (
        conversationId: string,
        kind: ConversationAvatarKind,
        version: string | null,
    ) => void;
    applyAgentAvatar: (agentId: string, version: string | null, borderColor: string | null) => void;
};

export function useInboxConversations(
    orgId: string,
    filters: InboxFilters,
): UseInboxConversations {
    const query = useMemo(() => buildInboxQuery(filters), [filters]);
    const [state, setState] = useState<InboxListState>({
        items: [],
        counts: null,
        nextCursor: null,
    });
    const [loading, setLoading] = useState(true);
    const [loadingMore, setLoadingMore] = useState(false);
    const [error, setError] = useState<unknown>(null);
    const [tick, setTick] = useState(0);
    const references = useMemo(() => collectConversationReferences(state.items), [state.items]);
    useEffect(() => {
        const releaseDepartments = addDepartmentReferences(orgId, references.departments);
        const releaseNumbers = addNumberReferences(orgId, references.numbers);
        return () => {
            releaseDepartments();
            releaseNumbers();
        };
    }, [orgId, references]);
    const signature = JSON.stringify(query);
    const requestSeq = useRef(0);
    const refreshSeq = useRef(0);
    const orgIdRef = useRef(orgId);
    orgIdRef.current = orgId;
    const queryRef = useRef(query);
    queryRef.current = query;
    const signatureRef = useRef(signature);
    signatureRef.current = signature;
    const itemsRef = useRef(state.items);
    itemsRef.current = state.items;

    useEffect(() => {
        let active = true;
        refreshSeq.current += 1;
        const seq = requestSeq.current + 1;
        requestSeq.current = seq;
        setLoading(true);
        setError(null);
        listConversations(orgId, query)
            .then((page: InboxPage) => {
                if (!active || requestSeq.current !== seq) return;
                setState({
                    items: page.items,
                    counts: page.counts ?? null,
                    nextCursor: page.next_cursor,
                });
                setLoading(false);
            })
            .catch((failure: unknown) => {
                if (!active || requestSeq.current !== seq) return;
                setState({ items: [], counts: null, nextCursor: null });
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

    const refresh = useCallback(() => {
        const currentQuery = queryRef.current;
        const expected = signatureRef.current;
        const limit = Math.max(currentQuery.limit ?? INBOX_PAGE_LIMIT, itemsRef.current.length);
        const seq = refreshSeq.current + 1;
        refreshSeq.current = seq;
        listConversations(orgIdRef.current, { ...currentQuery, limit })
            .then((page: InboxPage) => {
                if (refreshSeq.current !== seq) return;
                if (signatureRef.current !== expected) return;
                setState({
                    items: page.items,
                    counts: page.counts ?? null,
                    nextCursor: page.next_cursor,
                });
                setError(null);
            })
            .catch(() => undefined);
    }, []);

    const loadMore = useCallback(() => {
        if (state.nextCursor === null || loadingMore) return;
        const seq = requestSeq.current;
        setLoadingMore(true);
        listConversations(orgId, { ...query, cursor: state.nextCursor })
            .then((page: InboxPage) => {
                if (requestSeq.current !== seq) return;
                setState((previous) => ({
                    items: [...previous.items, ...page.items],
                    counts: page.counts ?? previous.counts,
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

    const applyEvent = useCallback((event: OrgEvent, actorId: string | null) => {
        setState((previous) => applyInboxEvent(previous, event, actorId));
    }, []);

    const applyAvatar = useCallback(
        (conversationId: string, kind: ConversationAvatarKind, version: string | null) => {
            setState((previous) => {
                const items = patchConversationAvatars(
                    previous.items,
                    conversationId,
                    kind,
                    version,
                );
                if (items === previous.items) return previous;
                return { ...previous, items };
            });
        },
        [],
    );

    const applyAgentAvatar = useCallback(
        (agentId: string, version: string | null, borderColor: string | null) => {
            setState((previous) => {
                const items = patchAgentAvatars(previous.items, agentId, version, borderColor);
                if (items === previous.items) return previous;
                return { ...previous, items };
            });
        },
        [],
    );

    return {
        items: state.items,
        counts: state.counts,
        nextCursor: state.nextCursor,
        loading,
        loadingMore,
        error,
        reload,
        refresh,
        loadMore,
        applyEvent,
        applyAvatar,
        applyAgentAvatar,
    };
}

export function refreshInboxDepartments(orgId: string): void {
    const entry = departmentResources.get(orgId);
    if (entry === undefined || entry.pending !== null) return;
    void fetchDepartments(orgId, entry);
}

export function useInboxDepartments(orgId: string): Department[] {
    const [departments, setDepartments] = useState<Department[]>(
        () => departmentResources.get(orgId)?.value ?? [],
    );
    useEffect(() => {
        const existing = departmentResources.get(orgId);
        const entry = existing ?? createResourceEntry<Department[]>();
        if (existing === undefined) departmentResources.set(orgId, entry);
        const listener = () => setDepartments(entry.value ?? []);
        entry.listeners.add(listener);
        listener();
        if (entry.value === null && entry.pending === null) void fetchDepartments(orgId, entry);
        const onFocus = () => updateResourceOnFocus(orgId, entry, fetchDepartments);
        const onVisibility = () => {
            if (document.visibilityState === "visible") onFocus();
        };
        window.addEventListener("focus", onFocus);
        document.addEventListener("visibilitychange", onVisibility);
        return () => {
            entry.listeners.delete(listener);
            window.removeEventListener("focus", onFocus);
            document.removeEventListener("visibilitychange", onVisibility);
            if (entry.listeners.size === 0) departmentResources.delete(orgId);
        };
    }, [orgId]);
    return departments;
}

export function useInboxConversationReferences(
    orgId: string,
    conversation: InboxConversation | null,
): void {
    const departmentId = conversation?.target_department_id ?? "";
    const numberId =
        conversation !== null && conversation.channel === "whatsapp"
            ? (conversation.integration_id ?? "")
            : "";
    useEffect(() => {
        const releaseDepartments = addDepartmentReferences(orgId, [departmentId]);
        const releaseNumbers = addNumberReferences(orgId, [numberId]);
        return () => {
            releaseDepartments();
            releaseNumbers();
        };
    }, [orgId, departmentId, numberId]);
}

function collectConversationReferences(items: readonly InboxConversation[]): {
    departments: string[];
    numbers: string[];
} {
    const departments = new Set<string>();
    const numbers = new Set<string>();
    for (const item of items) {
        const departmentId = item.target_department_id;
        if (typeof departmentId === "string" && departmentId !== "") {
            departments.add(departmentId);
        }
        if (item.channel !== "whatsapp") continue;
        const integrationId = item.integration_id;
        if (typeof integrationId === "string" && integrationId !== "") {
            numbers.add(integrationId);
        }
    }
    return { departments: Array.from(departments), numbers: Array.from(numbers) };
}
