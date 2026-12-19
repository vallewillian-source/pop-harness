import { isAppOriginUrl } from "./constants.js";

export type GuardContext = {
    serverOrigin: string | null;
    loginOrigin: string | null;
    appOrigin: string;
};

export type NavigationPolicy = {
    allowAppOrigin?: boolean;
    allowServerOrigins?: boolean;
    allowExternalOpen?: boolean;
};

export type NavigationDecision =
    | { action: "allow"; reason: string }
    | { action: "deny"; reason: string }
    | { action: "external"; url: string; reason: string };

export type WindowOpenDecision =
    | { action: "allow"; reason: string }
    | { action: "deny"; reason: string }
    | { action: "external"; url: string; reason: string };

export const ALLOWED_PERMISSIONS: ReadonlySet<string> = new Set([
    "notifications",
    "clipboard-sanitized-write",
    "clipboard-read",
    "fullscreen",
]);

const EXTERNAL_SCHEMES: ReadonlySet<string> = new Set(["http:", "https:", "mailto:", "tel:"]);

function parseUrl(value: string): URL | null {
    if (typeof value !== "string" || value.trim() === "") {
        return null;
    }
    try {
        return new URL(value);
    } catch {
        return null;
    }
}

function urlOrigin(parsed: URL): string | null {
    if (parsed.protocol === "app:") {
        if (parsed.username !== "" || parsed.password !== "") {
            return null;
        }
        return `${parsed.protocol}//${parsed.host}`;
    }
    if (parsed.origin === "null" || parsed.origin === "") {
        return null;
    }
    return parsed.origin;
}

function isHttpOrHttps(parsed: URL): boolean {
    return parsed.protocol === "http:" || parsed.protocol === "https:";
}

function hasCredentials(parsed: URL): boolean {
    return parsed.username !== "" || parsed.password !== "";
}

export function decideNavigation(
    targetUrl: string,
    isMainFrame: boolean,
    context: GuardContext,
    policy: NavigationPolicy = {},
): NavigationDecision {
    const allowAppOrigin = policy.allowAppOrigin ?? true;
    const allowServerOrigins = policy.allowServerOrigins ?? true;
    const allowExternalOpen = policy.allowExternalOpen ?? true;
    const parsed = parseUrl(targetUrl);
    if (parsed === null) {
        return { action: "deny", reason: "invalid_url" };
    }
    const scheme = parsed.protocol.toLowerCase();
    if (scheme === "app:") {
        if (allowAppOrigin && isAppOriginUrl(targetUrl, context.appOrigin)) {
            return { action: "allow", reason: "app_origin" };
        }
        return { action: "deny", reason: allowAppOrigin ? "foreign_app_origin" : "app_origin_disallowed" };
    }
    if (scheme === "http:" || scheme === "https:") {
        if (hasCredentials(parsed)) {
            return { action: "deny", reason: "credentials_in_url" };
        }
        const origin = parsed.origin;
        const matchesServer =
            (context.serverOrigin !== null && origin === context.serverOrigin) ||
            (context.loginOrigin !== null && origin === context.loginOrigin);
        if (matchesServer) {
            if (!allowServerOrigins) {
                return { action: "deny", reason: "server_navigation_disallowed" };
            }
            return { action: "allow", reason: "server_origin" };
        }
        if (isMainFrame && allowExternalOpen) {
            return { action: "external", url: targetUrl, reason: "foreign_http" };
        }
        return { action: "deny", reason: "foreign_http" };
    }
    if (scheme === "mailto:" || scheme === "tel:") {
        if (isMainFrame && allowExternalOpen) {
            return { action: "external", url: targetUrl, reason: "external_scheme" };
        }
        return { action: "deny", reason: "external_scheme" };
    }
    return { action: "deny", reason: `blocked_scheme:${scheme}` };
}

export function blobOrigin(targetUrl: string): string | null {
    if (typeof targetUrl !== "string" || !targetUrl.startsWith("blob:")) {
        return null;
    }
    const inner = targetUrl.slice("blob:".length);
    const parsed = parseUrl(inner);
    if (parsed === null) {
        return null;
    }
    if (parsed.protocol === "http:" || parsed.protocol === "https:") {
        if (hasCredentials(parsed)) {
            return null;
        }
        return parsed.origin;
    }
    if (parsed.protocol === "app:") {
        if (hasCredentials(parsed)) {
            return null;
        }
        return `${parsed.protocol}//${parsed.host}`;
    }
    return null;
}

function originOfOpener(value: string | null): string | null {
    if (value === null) {
        return null;
    }
    const parsed = parseUrl(value);
    if (parsed === null) {
        return null;
    }
    if (parsed.protocol === "http:" || parsed.protocol === "https:") {
        if (hasCredentials(parsed)) {
            return null;
        }
        return parsed.origin;
    }
    if (parsed.protocol === "blob:") {
        return blobOrigin(value);
    }
    if (parsed.protocol === "app:") {
        if (hasCredentials(parsed)) {
            return null;
        }
        return `${parsed.protocol}//${parsed.host}`;
    }
    return null;
}

export function decideWindowOpen(
    targetUrl: string,
    context: GuardContext,
    openerUrl: string | null = null,
): WindowOpenDecision {
    const parsed = parseUrl(targetUrl);
    if (parsed === null) {
        return { action: "deny", reason: "invalid_url" };
    }
    const scheme = parsed.protocol.toLowerCase();
    if (scheme === "http:" || scheme === "https:") {
        if (hasCredentials(parsed)) {
            return { action: "deny", reason: "credentials_in_url" };
        }
        return { action: "external", url: targetUrl, reason: "external_http" };
    }
    if (scheme === "mailto:" || scheme === "tel:") {
        return { action: "external", url: targetUrl, reason: "external_scheme" };
    }
    if (scheme === "blob:") {
        const origin = blobOrigin(targetUrl);
        if (origin === null) {
            return { action: "deny", reason: "invalid_blob_origin" };
        }
        if (context.serverOrigin === null || origin !== context.serverOrigin) {
            return { action: "deny", reason: "blob_not_server_origin" };
        }
        const openerOrigin = originOfOpener(openerUrl);
        if (openerOrigin === null) {
            return { action: "deny", reason: "missing_opener" };
        }
        if (openerOrigin !== context.serverOrigin) {
            return { action: "deny", reason: "opener_not_server_origin" };
        }
        return { action: "allow", reason: "same_origin_blob" };
    }
    return { action: "deny", reason: `blocked_scheme:${scheme}` };
}

export function decidePermission(permission: string, requestingUrl: string, context: GuardContext): boolean {
    if (typeof permission !== "string" || !ALLOWED_PERMISSIONS.has(permission)) {
        return false;
    }
    if (context.serverOrigin === null) {
        return false;
    }
    const parsed = parseUrl(requestingUrl);
    if (parsed === null) {
        return false;
    }
    if (!isHttpOrHttps(parsed) || hasCredentials(parsed)) {
        return false;
    }
    return parsed.origin === context.serverOrigin;
}

export function isAllowedExternalUrl(value: string): boolean {
    const parsed = parseUrl(value);
    if (parsed === null) {
        return false;
    }
    const scheme = parsed.protocol.toLowerCase();
    if (!EXTERNAL_SCHEMES.has(scheme)) {
        return false;
    }
    if ((scheme === "http:" || scheme === "https:") && hasCredentials(parsed)) {
        return false;
    }
    return true;
}

export function isOfflineFailureTrigger(errorCode: number, isMainFrame: boolean): boolean {
    if (!isMainFrame) {
        return false;
    }
    if (errorCode === -3) {
        return false;
    }
    return true;
}

export function originForCurrentUrl(value: string): string | null {
    const parsed = parseUrl(value);
    if (parsed === null) {
        return null;
    }
    if (isHttpOrHttps(parsed)) {
        return parsed.origin;
    }
    if (parsed.protocol === "app:" && !hasCredentials(parsed)) {
        return `${parsed.protocol}//${parsed.host}`;
    }
    return urlOrigin(parsed);
}
