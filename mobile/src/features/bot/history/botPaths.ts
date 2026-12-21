export function botHistoryPath(orgId: string): string {
    return `/orgs/${encodeURIComponent(orgId)}/bot`;
}

export function botThreadPath(orgId: string, threadId: string): string {
    return `${botHistoryPath(orgId)}/${encodeURIComponent(threadId)}`;
}

export function botInboxPath(orgId: string, conversationId: string): string {
    return `/orgs/${encodeURIComponent(orgId)}/inbox/${encodeURIComponent(conversationId)}`;
}
