import { request } from "./client";
import type { MediaKind } from "./conversation";

export const LIMIT_UNREAD = 200;

export type InboxOwnerType = "agent" | "human" | "queue" | "closed";

export type InboxPerson = {
    id: string;
    name: string;
};

export type InboxLastMessageMedia = {
    kind?: MediaKind | null;
    duration_ms?: number | null;
    name?: string | null;
    transcription?: string | null;
};

export type InboxLastMessage = {
    text: string;
    at: number;
    origin: string;
    author_name: string | null;
    media?: InboxLastMessageMedia | null;
};

export type InboxCounts = {
    all: number;
    queue: number;
    mine: number;
    ai: number;
    unread: number;
    closed: number;
};

export type InboxConversation = {
    id: string;
    org_id: string;
    agent_id: string | null;
    integration_id?: string | null;
    channel_owner_actor_id?: string | null;
    channel: string;
    status: string;
    personal?: boolean;
    external_peer: string | null;
    client_name?: string | null;
    agent_name?: string | null;
    agent?: InboxPerson | null;
    summary: string | null;
    target_department_id: string | null;
    assignee_id: string | null;
    assignee?: InboxPerson | null;
    owner_type?: InboxOwnerType | string | null;
    assigned_at?: number | null;
    transferred_at?: number | null;
    closed_by?: InboxPerson | null;
    closed_by_name?: string | null;
    version: number;
    created_at: number;
    updated_at: number;
    last_message_at: number | null;
    last_message?: InboxLastMessage | null;
    unread?: number;
    last_read_message_id?: string | null;
    avatar_version?: string | null;
    account_avatar_version?: string | null;
    agent_avatar_version?: string | null;
    agent_avatar_border_color?: string | null;
};

export type ConversationAvatarKind = "contact" | "account";

export function patchConversationAvatar(
    conversation: InboxConversation,
    kind: ConversationAvatarKind,
    version: string | null,
): InboxConversation {
    const field = kind === "account" ? "account_avatar_version" : "avatar_version";
    const current = conversation[field] ?? null;
    const next = version === null || version === "" ? null : version;
    if (current === next) return conversation;
    return { ...conversation, [field]: next };
}

export function patchConversationAvatars(
    items: InboxConversation[],
    conversationId: string,
    kind: ConversationAvatarKind,
    version: string | null,
): InboxConversation[] {
    let changed = false;
    const next = items.map((item) => {
        if (item.id !== conversationId) return item;
        const patched = patchConversationAvatar(item, kind, version);
        if (patched !== item) changed = true;
        return patched;
    });
    return changed ? next : items;
}

export function patchConversationAgentAvatar(
    conversation: InboxConversation,
    version: string | null,
    borderColor: string | null,
): InboxConversation {
    const nextVersion = version === null || version === "" ? null : version;
    const nextColor = borderColor === null || borderColor === "" ? null : borderColor;
    if (
        (conversation.agent_avatar_version ?? null) === nextVersion &&
        (conversation.agent_avatar_border_color ?? null) === nextColor
    ) {
        return conversation;
    }
    return {
        ...conversation,
        agent_avatar_version: nextVersion,
        agent_avatar_border_color: nextColor,
    };
}

export function patchAgentAvatars(
    items: InboxConversation[],
    agentId: string,
    version: string | null,
    borderColor: string | null,
): InboxConversation[] {
    let changed = false;
    const next = items.map((item) => {
        if (item.agent_id !== agentId) return item;
        const patched = patchConversationAgentAvatar(item, version, borderColor);
        if (patched !== item) changed = true;
        return patched;
    });
    return changed ? next : items;
}

export type InboxQuery = {
    limit?: number;
    cursor?: string | null;
    status?: "open" | "transferred" | "closed";
    sort?: "recent";
    channel?: string;
    department?: string;
    assignee?: string;
    unassigned?: boolean;
    unread?: boolean;
    q?: string;
    queue?: boolean;
    line?: "company" | "personal";
    line_owner?: "me";
};

export type InboxPage = {
    items: InboxConversation[];
    next_cursor: string | null;
    counts?: InboxCounts;
};

export type ConversationRead = {
    conversation_id: string;
    actor_id: string;
    last_read_message_id: string | null;
    updated_at: number;
};

export type DepartmentCount = {
    department_id: string;
    open: number;
    unread: number;
    waiting: number;
    activity: boolean;
};

export type DepartmentCounts = {
    departments: DepartmentCount[];
};

export function conversationsPath(org: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/conversations`;
}

export function departmentCountsPath(org: string): string {
    return `${conversationsPath(org)}/department-counts`;
}

export function conversationPath(org: string, conversationId: string): string {
    return `${conversationsPath(org)}/${encodeURIComponent(conversationId)}`;
}

function queryString(query: InboxQuery): string {
    const parameters = new URLSearchParams();
    if (query.limit !== undefined) parameters.set("limit", String(query.limit));
    if (query.cursor) parameters.set("cursor", query.cursor);
    if (query.status) parameters.set("status", query.status);
    if (query.sort) parameters.set("sort", query.sort);
    if (query.channel) parameters.set("channel", query.channel);
    if (query.department) parameters.set("department", query.department);
    if (query.assignee) parameters.set("assignee", query.assignee);
    if (query.unassigned !== undefined) parameters.set("unassigned", String(query.unassigned));
    if (query.unread !== undefined) parameters.set("unread", String(query.unread));
    if (query.q) parameters.set("q", query.q);
    if (query.queue !== undefined) parameters.set("queue", String(query.queue));
    if (query.line) parameters.set("line", query.line);
    if (query.line_owner) parameters.set("line_owner", query.line_owner);
    const text = parameters.toString();
    return text ? `?${text}` : "";
}

export async function listConversations(
    org: string,
    query: InboxQuery = {},
): Promise<InboxPage> {
    return request<InboxPage>(`${conversationsPath(org)}${queryString(query)}`);
}

export async function loadDepartmentCounts(org: string): Promise<DepartmentCount[]> {
    const response = await request<DepartmentCounts>(departmentCountsPath(org));
    return response.departments;
}

export async function markConversationRead(
    org: string,
    conversationId: string,
    lastReadMessageId: string | null = null,
): Promise<ConversationRead> {
    return request<ConversationRead>(`${conversationPath(org, conversationId)}/read`, {
        method: "POST",
        body: JSON.stringify({ last_read_message_id: lastReadMessageId }),
    });
}

export function unreadCounts(page: InboxPage): Record<string, number> {
    const counts: Record<string, number> = {};
    for (const item of page.items) {
        const unread = item.unread ?? 0;
        if (unread > 0) counts[item.id] = unread;
    }
    return counts;
}

export async function loadUnreadCounts(org: string): Promise<Record<string, number>> {
    const page = await listConversations(org, { unread: true, limit: LIMIT_UNREAD });
    return unreadCounts(page);
}

export async function loadUnreadConversationCount(org: string): Promise<number> {
    const page = await listConversations(org, { limit: 1, line: "company" });
    return page.counts?.unread ?? 0;
}

export async function loadUnreadPersonalConversationCount(org: string): Promise<number> {
    const page = await listConversations(org, {
        limit: 1,
        line: "personal",
        line_owner: "me",
        unread: true,
    });
    return page.counts?.unread ?? 0;
}

export async function loadUnreadMineConversationCount(org: string): Promise<number> {
    const page = await listConversations(org, {
        assignee: "me",
        unread: true,
        limit: LIMIT_UNREAD,
    });
    return page.items.length;
}
