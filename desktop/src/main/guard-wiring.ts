import {
    decideNavigation,
    decidePermission,
    decideWindowOpen,
    isAllowedExternalUrl,
    type GuardContext,
    type NavigationPolicy,
} from "./guards.js";
import { buildPopupWindowOptions, type PopupWindowOptions } from "./prefs.js";

export type NavigableEvent = {
    preventDefault(): void;
    url?: string;
    isMainFrame?: boolean;
};

export type WindowOpenHandlerResult =
    | { action: "allow"; overrideBrowserWindowOptions?: PopupWindowOptions }
    | { action: "deny" };

export interface GuardTarget {
    on(
        event: "will-navigate",
        listener: (event: NavigableEvent, legacyUrl?: string, legacyInPlace?: boolean, legacyIsMainFrame?: boolean) => void,
    ): unknown;
    on(
        event: "will-redirect",
        listener: (event: NavigableEvent, legacyUrl?: string, legacyInPlace?: boolean, legacyIsMainFrame?: boolean) => void,
    ): unknown;
    on(event: "will-frame-navigate", listener: (event: NavigableEvent) => void): unknown;
    on(event: "will-attach-webview", listener: (event: { preventDefault(): void }) => void): unknown;
    getURL?(): string;
    setWindowOpenHandler(handler: (details: { url: string }) => WindowOpenHandlerResult): void;
}

export type PermissionRequestDetails = {
    requestingUrl?: string;
};

export interface PermissionSession {
    setDevicePermissionHandler?(handler: (details: unknown) => boolean): void;
    setPermissionRequestHandler(
        handler: (
            contents: { getURL?: () => string } | null,
            permission: string,
            callback: (granted: boolean) => void,
            details: PermissionRequestDetails,
        ) => void,
    ): void;
    setPermissionCheckHandler(
        handler: (
            contents: { getURL?: () => string } | null,
            permission: string,
            requestingOrigin: string,
            details: unknown,
        ) => boolean,
    ): void;
}

export type GuardInstallerDeps = {
    getContext: () => GuardContext;
    openExternal: (url: string) => void | Promise<void>;
    popupBackgroundColor: () => string;
};

const LOCAL_CONTENTS_POLICY: NavigationPolicy = {
    allowAppOrigin: true,
    allowServerOrigins: false,
    allowExternalOpen: true,
};

const REMOTE_CONTENTS_POLICY: NavigationPolicy = {
    allowAppOrigin: false,
    allowServerOrigins: true,
    allowExternalOpen: true,
};

export function openExternalSafely(
    openExternal: (url: string) => void | Promise<void>,
    url: string,
): boolean {
    if (!isAllowedExternalUrl(url)) {
        return false;
    }
    try {
        const result = openExternal(url);
        if (result !== undefined && typeof (result as Promise<void>).catch === "function") {
            void (result as Promise<void>).catch(() => undefined);
        }
        return true;
    } catch {
        return false;
    }
}

function eventUrl(event: NavigableEvent, legacyUrl?: string): string {
    if (typeof event.url === "string") {
        return event.url;
    }
    return typeof legacyUrl === "string" ? legacyUrl : "";
}

function eventIsMainFrame(event: NavigableEvent, fallback: boolean): boolean {
    if (typeof event.isMainFrame === "boolean") {
        return event.isMainFrame;
    }
    return fallback;
}

export class GuardInstaller {
    private readonly installed = new WeakSet<object>();
    private readonly localContents = new WeakSet<object>();
    private readonly recentExternal = new Map<string, number>();

    constructor(private readonly deps: GuardInstallerDeps) {}

    markLocal(contents: object): void {
        this.localContents.add(contents);
    }

    install(contents: object): void {
        if (this.installed.has(contents)) {
            return;
        }
        this.installed.add(contents);
        const target = contents as unknown as GuardTarget;
        const handleNavigation = (
            event: NavigableEvent,
            legacyUrl?: string,
            _legacyInPlace?: boolean,
            legacyIsMainFrame?: boolean,
        ): void => {
            const url = eventUrl(event, legacyUrl);
            const isMainFrame = eventIsMainFrame(event, legacyIsMainFrame ?? true);
            const context = this.deps.getContext();
            const policy = this.localContents.has(contents) ? LOCAL_CONTENTS_POLICY : REMOTE_CONTENTS_POLICY;
            const decision = decideNavigation(url, isMainFrame, context, policy);
            if (decision.action === "allow") {
                return;
            }
            event.preventDefault();
            if (decision.action === "external" && isMainFrame) {
                this.openExternalOnce(decision.url);
            }
        };
        target.on("will-navigate", handleNavigation);
        target.on("will-redirect", handleNavigation);
        target.on("will-frame-navigate", (event) => handleNavigation(event));
        target.on("will-attach-webview", (event) => {
            event.preventDefault();
        });
        target.setWindowOpenHandler((details) => {
            const openerUrl = typeof target.getURL === "function" ? target.getURL() : "";
            const decision = decideWindowOpen(details.url, this.deps.getContext(), openerUrl);
            if (decision.action === "allow") {
                return {
                    action: "allow",
                    overrideBrowserWindowOptions: buildPopupWindowOptions(this.deps.popupBackgroundColor()),
                };
            }
            if (decision.action === "external") {
                this.openExternalOnce(decision.url);
            }
            return { action: "deny" };
        });
    }

    private openExternalOnce(url: string): void {
        const now = Date.now();
        const previous = this.recentExternal.get(url);
        if (previous !== undefined && now - previous < 250) {
            return;
        }
        if (this.recentExternal.size > 32) {
            this.recentExternal.clear();
        }
        this.recentExternal.set(url, now);
        openExternalSafely(this.deps.openExternal, url);
    }
}

export function installSessionGuards(
    session: PermissionSession,
    deps: { getContext: () => GuardContext },
): void {
    if (typeof session.setDevicePermissionHandler === "function") {
        session.setDevicePermissionHandler(() => false);
    }
    session.setPermissionRequestHandler((_contents, permission, callback, details) => {
        const detailsUrl = details !== null && typeof details === "object" ? details.requestingUrl : undefined;
        const requestingUrl = typeof detailsUrl === "string" ? detailsUrl : "";
        if (requestingUrl === "") {
            callback(false);
            return;
        }
        callback(decidePermission(permission, requestingUrl, deps.getContext()));
    });
    session.setPermissionCheckHandler((_contents, permission, requestingOrigin) => {
        return decidePermission(permission, requestingOrigin, deps.getContext());
    });
}
