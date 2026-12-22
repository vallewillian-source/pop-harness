export type ShellTabId = "inbox" | "internal" | "bot" | "account";

export const SHELL_TAB_IDS: readonly ShellTabId[] = ["inbox", "internal", "bot", "account"];

export function orgPath(orgId: string, tab: ShellTabId = "inbox"): string {
    return `/orgs/${encodeURIComponent(orgId)}/${tab}`;
}

export function activeTabFromPath(pathname: string): ShellTabId {
    const area = pathname.split("/").filter(Boolean)[2];
    if (area === "internal" || area === "bot" || area === "account") return area;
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
