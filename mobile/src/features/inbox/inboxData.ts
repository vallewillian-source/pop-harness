import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { platform } from "@console/platform";
import { request } from "@console/api/client";
import {
    ORG_EVENT_MESSAGE_CREATED,
    ORG_EVENT_READ_UPDATED,
    type OrgEvent,
} from "@console/api/events";
import {
    listConversations,
    loadDepartmentCounts,
    patchAgentAvatars,
    patchConversationAvatars,
    type ConversationAvatarKind,
    type DepartmentCount,
    type InboxConversation,
    type InboxCounts,
    type InboxPage,
    type InboxQuery,
} from "@console/api/inbox";
import { listStructure, type Department } from "@console/api/structure";
import { formatPhone } from "@console/i18n/format";
import { messagePreviewText } from "@console/media/mediaText";
import { getLocale, type Locale } from "../../i18n";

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

export const INBOX_SCOPE_ORDER: readonly InboxScope[] = [
    "queue",
    "mine",
    "all",
    "ai",
    "closed",
];

export type InboxOwnerKind = "human-you" | "human-other" | "ai" | "queue" | "closed";

export type Translate = (key: string, params?: Record<string, string | number>) => string;

export function inboxScopeFromParam(value: string | null): InboxScope {
    switch (value) {
        case "queue":
        case "mine":
        case "ai":
        case "closed":
            return value;
        default:
            return "all";
    }
}

export function buildInboxQuery(filters: InboxFilters): InboxQuery {
    const query: InboxQuery = { limit: INBOX_PAGE_LIMIT, sort: "recent", line: "company" };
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

export function memberLineOwnerId(conversation: InboxConversation): string | null {
    if (conversation.agent_id !== null) return null;
    const raw = conversation.channel_owner_actor_id;
    if (typeof raw !== "string") return null;
    const trimmed = raw.trim();
    return trimmed === "" ? null : trimmed;
}

export type OrgPerson = {
    actorId: string;
    name: string;
};

export type MemberLineOwner = {
    actorId: string;
    name: string;
};

export function personNameFallback(actorId: string): string {
    const trimmed = actorId.trim();
    if (!trimmed.startsWith("user:")) return trimmed;
    const short = trimmed.slice("user:".length);
    return short === "" ? trimmed : short;
}

export function memberLineOwner(
    conversation: InboxConversation,
    people: readonly OrgPerson[],
): MemberLineOwner | null {
    const actorId = memberLineOwnerId(conversation);
    if (actorId === null) return null;
    const person =
        people.find((entry) => entry.actorId === actorId) ??
        people.find((entry) => sameActor(entry.actorId, actorId));
    const name = person?.name?.trim() ?? "";
    return { actorId, name: name === "" ? personNameFallback(actorId) : name };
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

const KIND_WHATSAPP = "whatsapp";

const CHANNEL_PHONE_KEYS = ["phone", "telefone", "numero", "number"] as const;

export type OrgIntegration = {
    id: string;
    kind: string;
    configuration?: Record<string, unknown> | null;
};

const INTEGRATION_PAGE_LIMIT = 200;

async function listOrgIntegrations(org: string): Promise<OrgIntegration[]> {
    const response = await request<{
        items?: OrgIntegration[];
        next_cursor?: string | null;
    }>(
        `/admin/v1/orgs/${encodeURIComponent(org)}/integrations?limit=${INTEGRATION_PAGE_LIMIT}`,
    );
    return Array.isArray(response.items) ? response.items : [];
}

function isWhatsappKind(kind: string): boolean {
    return kind.trim().toLowerCase() === KIND_WHATSAPP;
}

function whatsappPhone(integration: OrgIntegration): string {
    const configuration = integration.configuration;
    if (!configuration) return "";
    for (const key of CHANNEL_PHONE_KEYS) {
        const value = configuration[key];
        if (typeof value === "string" && value.trim()) return value.trim();
    }
    return "";
}

export function whatsappNumberMap(integrations: OrgIntegration[]): Map<string, string> {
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

const MEMBER_PAGE_LIMIT = 200;

type MemberActor = {
    actor_id?: unknown;
    display_name?: unknown;
};

type MemberGroup = {
    actor_ids?: unknown;
    actors?: unknown;
};

type MembersPage = {
    items?: unknown;
    next_cursor?: unknown;
};

function normalizeMemberText(value: unknown): string {
    return typeof value === "string" ? value.trim() : "";
}

function membersPagePath(orgId: string, cursor: string | null): string {
    const parameters = new URLSearchParams({ limit: String(MEMBER_PAGE_LIMIT) });
    if (cursor !== null) parameters.set("cursor", cursor);
    return `/admin/v1/orgs/${encodeURIComponent(orgId)}/members?${parameters.toString()}`;
}

function nextMembersCursor(page: MembersPage | null | undefined): string | null {
    if (page === null || page === undefined) return null;
    const raw = page.next_cursor;
    return typeof raw === "string" && raw.trim() !== "" ? raw : null;
}

async function listOrgPeople(orgId: string): Promise<OrgPerson[]> {
    const org = orgId.trim();
    if (org === "") return [];
    const actorIds: string[] = [];
    const seen = new Set<string>();
    const names = new Map<string, string>();
    const cursors = new Set<string>();
    let cursor: string | null = null;
    for (;;) {
        const page = await request<MembersPage | null>(membersPagePath(org, cursor));
        const items =
            page !== null && page !== undefined && Array.isArray(page.items) ? page.items : [];
        for (const item of items) {
            if (item === null || typeof item !== "object") continue;
            const group = item as MemberGroup;
            if (Array.isArray(group.actors)) {
                for (const entry of group.actors) {
                    if (entry === null || typeof entry !== "object") continue;
                    const actor = entry as MemberActor;
                    const actorId = normalizeMemberText(actor.actor_id);
                    const displayName = normalizeMemberText(actor.display_name);
                    if (actorId !== "" && displayName !== "" && !names.has(actorId)) {
                        names.set(actorId, displayName);
                    }
                }
            }
            if (!Array.isArray(group.actor_ids)) continue;
            for (const rawActor of group.actor_ids) {
                const actorId = normalizeMemberText(rawActor);
                if (actorId === "" || seen.has(actorId)) continue;
                seen.add(actorId);
                actorIds.push(actorId);
            }
        }
        const next = nextMembersCursor(page);
        if (next === null || cursors.has(next)) break;
        cursors.add(next);
        cursor = next;
    }
    return actorIds
        .map((actorId) => ({
            actorId,
            name: names.get(actorId) ?? personNameFallback(actorId),
        }))
        .sort((left, right) => left.name.localeCompare(right.name));
}

const CONFIG_REFRESH_INTERVAL_MS = 30_000;

type CacheEntry<T> = {
    value: T | null;
    fetchedAt: number;
    pending: Promise<void> | null;
    listeners: Set<() => void>;
};

const departmentsByOrg = new Map<string, CacheEntry<Department[]>>();
const numbersByOrg = new Map<string, CacheEntry<Map<string, string>>>();
const countsByOrg = new Map<string, CacheEntry<Record<string, DepartmentCount>>>();
const peopleByOrg = new Map<string, OrgPerson[]>();

function newEntry<T>(): CacheEntry<T> {
    return { value: null, fetchedAt: 0, pending: null, listeners: new Set() };
}

function notifyEntry<T>(entry: CacheEntry<T>): void {
    for (const listener of entry.listeners) listener();
}

function refreshStale<T>(
    entry: CacheEntry<T>,
    fetch: () => Promise<void>,
): void {
    if (entry.pending !== null) return;
    if (Date.now() - entry.fetchedAt < CONFIG_REFRESH_INTERVAL_MS) return;
    void fetch();
}

function loadDepartments(orgId: string, entry: CacheEntry<Department[]>): Promise<void> {
    if (entry.pending !== null) return entry.pending;
    const startedAt = Date.now();
    let pending: Promise<void> | null = null;
    pending = listStructure("department", orgId)
        .then((items) => {
            entry.value = items.filter(
                (item): item is Department => "status" in item && item.status !== "archived",
            );
            entry.fetchedAt = startedAt;
        })
        .catch(() => {
            if (entry.value === null) entry.value = [];
            entry.fetchedAt = startedAt;
        })
        .finally(() => {
            if (entry.pending !== pending) return;
            entry.pending = null;
            notifyEntry(entry);
        });
    entry.pending = pending;
    return pending;
}

function loadNumbers(
    orgId: string,
    entry: CacheEntry<Map<string, string>>,
): Promise<void> {
    if (entry.pending !== null) return entry.pending;
    const startedAt = Date.now();
    let pending: Promise<void> | null = null;
    pending = listOrgIntegrations(orgId)
        .then((items) => {
            entry.value = whatsappNumberMap(items);
            entry.fetchedAt = startedAt;
        })
        .catch(() => {
            if (entry.value === null) entry.value = new Map();
            entry.fetchedAt = startedAt;
        })
        .finally(() => {
            if (entry.pending !== pending) return;
            entry.pending = null;
            notifyEntry(entry);
        });
    entry.pending = pending;
    return pending;
}

function loadCounts(
    orgId: string,
    entry: CacheEntry<Record<string, DepartmentCount>>,
): Promise<void> {
    if (entry.pending !== null) return entry.pending;
    let pending: Promise<void> | null = null;
    pending = loadDepartmentCounts(orgId)
        .then((items) => {
            const next: Record<string, DepartmentCount> = {};
            for (const item of items) next[item.department_id] = item;
            entry.value = next;
        })
        .catch(() => undefined)
        .finally(() => {
            if (entry.pending !== pending) return;
            entry.pending = null;
            notifyEntry(entry);
        });
    entry.pending = pending;
    return pending;
}

export function refreshInboxDepartments(orgId: string): void {
    const entry = departmentsByOrg.get(orgId);
    if (entry === undefined || entry.pending !== null) return;
    void loadDepartments(orgId, entry);
}

export function useInboxDepartments(orgId: string, enabled = true): Department[] {
    const [departments, setDepartments] = useState<Department[]>(() =>
        enabled ? (departmentsByOrg.get(orgId)?.value ?? []) : [],
    );
    useEffect(() => {
        if (!enabled) return;
        const existing = departmentsByOrg.get(orgId);
        const entry = existing ?? newEntry<Department[]>();
        if (existing === undefined) departmentsByOrg.set(orgId, entry);
        const listener = () => setDepartments(entry.value ?? []);
        entry.listeners.add(listener);
        listener();
        if (entry.value === null && entry.pending === null) void loadDepartments(orgId, entry);
        const unsubscribe = platform().appFocus.subscribe(() => {
            refreshStale(entry, () => loadDepartments(orgId, entry));
        });
        return () => {
            entry.listeners.delete(listener);
            unsubscribe();
            if (entry.listeners.size === 0) departmentsByOrg.delete(orgId);
        };
    }, [orgId, enabled]);
    return departments;
}

export function useInboxWhatsappNumbers(orgId: string): WhatsappNumberMap {
    const [numbers, setNumbers] = useState<Map<string, string>>(
        () => numbersByOrg.get(orgId)?.value ?? new Map(),
    );
    useEffect(() => {
        const existing = numbersByOrg.get(orgId);
        const entry = existing ?? newEntry<Map<string, string>>();
        if (existing === undefined) numbersByOrg.set(orgId, entry);
        const listener = () => setNumbers(entry.value ?? new Map());
        entry.listeners.add(listener);
        listener();
        if (entry.value === null && entry.pending === null) void loadNumbers(orgId, entry);
        const unsubscribe = platform().appFocus.subscribe(() => {
            refreshStale(entry, () => loadNumbers(orgId, entry));
        });
        return () => {
            entry.listeners.delete(listener);
            unsubscribe();
            if (entry.listeners.size === 0) numbersByOrg.delete(orgId);
        };
    }, [orgId]);
    return numbers;
}

export type DepartmentCountMap = Record<string, DepartmentCount>;

export function useDepartmentCounts(orgId: string): {
    counts: DepartmentCountMap;
    refresh: () => void;
} {
    const [counts, setCounts] = useState<DepartmentCountMap>(
        () => countsByOrg.get(orgId)?.value ?? {},
    );
    useEffect(() => {
        const existing = countsByOrg.get(orgId);
        const entry = existing ?? newEntry<DepartmentCountMap>();
        if (existing === undefined) countsByOrg.set(orgId, entry);
        const listener = () => setCounts(entry.value ?? {});
        entry.listeners.add(listener);
        listener();
        if (entry.value === null && entry.pending === null) {
            void loadCounts(orgId, entry);
        }
        const unsubscribe = platform().appFocus.subscribe(() => {
            refreshStale(entry, () => loadCounts(orgId, entry));
        });
        return () => {
            entry.listeners.delete(listener);
            unsubscribe();
            if (entry.listeners.size === 0) countsByOrg.delete(orgId);
        };
    }, [orgId]);
    const refresh = useCallback(() => {
        const existing = countsByOrg.get(orgId);
        const entry = existing ?? newEntry<DepartmentCountMap>();
        if (existing === undefined) countsByOrg.set(orgId, entry);
        entry.fetchedAt = 0;
        void loadCounts(orgId, entry);
    }, [orgId]);
    return { counts, refresh };
}

export function useOrgPeople(orgId: string, enabled: boolean): readonly OrgPerson[] {
    const [people, setPeople] = useState<OrgPerson[]>(() => peopleByOrg.get(orgId) ?? []);
    useEffect(() => {
        if (!enabled || orgId === "") return;
        const cached = peopleByOrg.get(orgId);
        if (cached !== undefined) {
            setPeople(cached);
            return;
        }
        let active = true;
        void listOrgPeople(orgId)
            .then((items) => {
                peopleByOrg.set(orgId, items);
                if (active) setPeople(items);
            })
            .catch(() => undefined);
        return () => {
            active = false;
        };
    }, [orgId, enabled]);
    return people;
}

export function conversationName(conversation: InboxConversation): string {
    const client = conversation.client_name?.trim() ?? "";
    if (client !== "") return client;
    return formatPhone(conversation.external_peer);
}

export function channelKey(channel: string): string | null {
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

export function relativeStamp(at: number, now: number, translate: Translate): string {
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

export function compactStamp(at: number, now: number, translate: Translate): string {
    const elapsed = Math.max(0, now - at);
    if (elapsed < 60_000) return translate("inbox.relativeNow");
    if (elapsed >= 24 * 3_600_000 && elapsed < 48 * 3_600_000) {
        return translate("inbox.relativeYesterday");
    }
    return compactDuration(Math.floor(elapsed / 60_000), translate);
}

export function compactDuration(minutes: number, translate: Translate): string {
    if (minutes < 60) return translate("inbox.durationMinutes", { count: minutes });
    if (minutes < 24 * 60) {
        return translate("inbox.durationHours", { count: Math.floor(minutes / 60) });
    }
    return translate("inbox.durationDays", { count: Math.floor(minutes / (24 * 60)) });
}

export type PreviewContent = {
    author: string | null;
    text: string;
};

export function previewAuthor(
    conversation: InboxConversation,
    actorName: string,
    translate: Translate,
    noAssistantLabel: string,
    locale: Locale = getLocale(),
): PreviewContent {
    const last = conversation.last_message;
    const text = messagePreviewText(
        { text: last?.text, media: last?.media ?? null },
        locale,
    );
    if (text.trim() === "") {
        const summary = conversation.summary?.trim() ?? "";
        return { author: null, text: summary === "" ? translate("inbox.noPreview") : summary };
    }
    const origin = last?.origin ?? "client";
    if (origin === "device") return { author: translate("conversation.authorDevice"), text };
    if (origin === "client" || origin === "system") return { author: null, text };
    if (origin === "agent") {
        if (conversation.agent_id === null) {
            return { author: noAssistantLabel, text };
        }
        const name =
            last?.author_name?.trim() ||
            conversation.agent?.name?.trim() ||
            conversation.agent_name?.trim() ||
            "";
        return {
            author: name === "" ? translate("inbox.ownerAiFallback") : name,
            text,
        };
    }
    const author = last?.author_name?.trim() ?? "";
    if (author === "") return { author: null, text };
    if (actorName.trim() !== "" && author === actorName.trim()) {
        return { author: translate("inbox.previewYou"), text };
    }
    return { author, text };
}

export function ownerWord(
    owner: InboxOwnerKind,
    agentName: string,
    assigneeName: string,
    waiting: number | null,
    closedBy: string,
    noAssistant: boolean,
    noAssistantLabel: string,
    translate: Translate,
): string {
    switch (owner) {
        case "ai":
            return noAssistant
                ? noAssistantLabel
                : translate("inbox.ownerAiLine", { name: agentName });
        case "human-you":
            return translate("inbox.ownerYouLine");
        case "human-other":
            return assigneeName === ""
                ? translate("inbox.ownerHumanLineFallback")
                : translate("inbox.ownerHumanLine", { name: assigneeName });
        case "queue":
            return waiting === null
                ? translate("inbox.ownerQueueTag")
                : translate("inbox.waitingFor", { duration: compactDuration(waiting, translate) });
        case "closed":
            return closedBy === ""
                ? translate("inbox.ownerClosedLine")
                : translate("inbox.ownerClosedBy", { name: closedBy });
    }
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
    refresh: () => Promise<void>;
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
    const loadingMoreRef = useRef(false);

    useEffect(() => {
        let active = true;
        refreshSeq.current += 1;
        const seq = requestSeq.current + 1;
        requestSeq.current = seq;
        loadingMoreRef.current = false;
        setLoading(true);
        setLoadingMore(false);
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

    const refresh = useCallback(async (): Promise<void> => {
        const currentQuery = queryRef.current;
        const expected = signatureRef.current;
        const limit = Math.max(currentQuery.limit ?? INBOX_PAGE_LIMIT, itemsRef.current.length);
        const seq = refreshSeq.current + 1;
        refreshSeq.current = seq;
        try {
            const page = await listConversations(orgIdRef.current, { ...currentQuery, limit });
            if (refreshSeq.current !== seq) return;
            if (signatureRef.current !== expected) return;
            setState({
                items: page.items,
                counts: page.counts ?? null,
                nextCursor: page.next_cursor,
            });
            setError(null);
        } catch {
            return;
        }
    }, []);

    const loadMore = useCallback(() => {
        if (state.nextCursor === null || loadingMoreRef.current) return;
        const seq = requestSeq.current;
        loadingMoreRef.current = true;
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
                loadingMoreRef.current = false;
                setLoadingMore(false);
            });
    }, [orgId, query, state.nextCursor]);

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
