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
