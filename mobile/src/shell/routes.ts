export type ShellTabId = "inbox" | "internal" | "contacts" | "bot" | "account";

export const SHELL_TAB_IDS: readonly ShellTabId[] = [
    "inbox",
    "internal",
    "contacts",
    "bot",
    "account",
];

export function orgPath(orgId: string, tab: ShellTabId = "inbox"): string {
    return `/orgs/${encodeURIComponent(orgId)}/${tab}`;
}

export function contactsPath(orgId: string): string {
    return orgPath(orgId, "contacts");
}

export function contactDetailsPath(orgId: string, contactId: string): string {
    return `${contactsPath(orgId)}/${encodeURIComponent(contactId)}`;
}

export function conversationPath(
    orgId: string,
    conversationId: string,
    personal: boolean,
): string {
    const base = `/orgs/${encodeURIComponent(orgId)}`;
    return personal
        ? `${base}/internal/line/${encodeURIComponent(conversationId)}`
        : `${base}/inbox/${encodeURIComponent(conversationId)}`;
}

export function internalConversationPath(orgId: string, conversationId: string): string {
    return `/orgs/${encodeURIComponent(orgId)}/internal/${encodeURIComponent(conversationId)}`;
}

export function internalNewConversationPath(
    orgId: string,
    type?: "direct" | "group",
): string {
    const base = `${orgPath(orgId, "internal")}/new`;
    return type === "group" ? `${base}?type=group` : base;
}

export function activeTabFromPath(pathname: string): ShellTabId {
    const area = pathname.split("/").filter(Boolean)[2];
    if (area === "internal" || area === "contacts" || area === "bot" || area === "account") {
        return area;
    }
    return "inbox";
}

export function isConversationPath(pathname: string): boolean {
    const segments = pathname.split(/[?#]/)[0].split("/").filter(Boolean);
    if (segments[0] !== "orgs" || segments.length < 4) return false;
    const area = segments[2];
    if (area === "inbox" || area === "bot") return true;
    if (area === "internal") {
        if (segments[3] === "line") return segments.length >= 5;
        if (segments[3] === "new") return false;
        return true;
    }
    return false;
}

export function isContactDetailPath(pathname: string): boolean {
    const segments = pathname.split(/[?#]/)[0].split("/").filter(Boolean);
    return segments[0] === "orgs" && segments.length >= 4 && segments[2] === "contacts";
}
