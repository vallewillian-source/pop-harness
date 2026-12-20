export type CapabilityState =
    | "desktop-app"
    | "insecure"
    | "unsupported"
    | "page-only"
    | "push";

export type BrowserHint =
    | "brave"
    | "safari"
    | "firefox"
    | "chromium"
    | "ios-browser"
    | "unknown";

export type ConsoleHostNotification = {
    title: string;
    body: string;
    tag: string;
    url: string;
    silent: boolean;
};

export type ConsoleHostLocalSession = {
    token: string;
};

export type ConsoleHostBridge = {
    readonly version: 1 | 2;
    isSupported(): Promise<boolean>;
    notify(notification: ConsoleHostNotification): Promise<boolean>;
    onActivate(callback: (url: string) => void): () => void;
    localSession?(): Promise<ConsoleHostLocalSession | null>;
};

declare global {
    interface Window {
        consoleHost?: ConsoleHostBridge;
    }
    var consoleHost: ConsoleHostBridge | undefined;
}

export type CapabilitySnapshot = {
    bridge: boolean;
    secureContext: boolean;
    notification: boolean;
    serviceWorker: boolean;
    pushManager: boolean;
    pushEnabled: boolean;
    userAgent: string;
    brave: boolean;
    ios: boolean;
    standalone: boolean;
};

export type NotificationCapability = {
    state: CapabilityState;
    hint: BrowserHint;
};

export type CapabilityScope = {
    consoleHost?: unknown;
    isSecureContext?: boolean;
    Notification?: unknown;
    PushManager?: unknown;
    navigator?: {
        userAgent?: string;
        brave?: unknown;
        platform?: string;
        maxTouchPoints?: number;
        serviceWorker?: unknown;
        standalone?: boolean;
    };
    matchMedia?: (query: string) => { matches: boolean };
};

function defaultScope(): CapabilityScope {
    return globalThis as unknown as CapabilityScope;
}

export function readConsoleHost(scope: CapabilityScope = defaultScope()): ConsoleHostBridge | null {
    const candidate = scope.consoleHost;
    if (candidate === null || typeof candidate !== "object") return null;
    const host = candidate as Partial<ConsoleHostBridge>;
    if (typeof host.notify !== "function") return null;
    return host as ConsoleHostBridge;
}

function hasNotification(scope: CapabilityScope): boolean {
    return scope.Notification !== undefined && scope.Notification !== null;
}

function hasPushManager(scope: CapabilityScope): boolean {
    return scope.PushManager !== undefined && scope.PushManager !== null;
}

function readStandalone(scope: CapabilityScope): boolean {
    if (scope.navigator?.standalone === true) return true;
    if (typeof scope.matchMedia !== "function") return false;
    try {
        return scope.matchMedia("(display-mode: standalone)")?.matches === true;
    } catch {
        return false;
    }
}

function readBrave(scope: CapabilityScope, userAgent: string): boolean {
    const brave = scope.navigator?.brave;
    if (brave !== undefined && brave !== null) return true;
    return /Brave\//i.test(userAgent);
}

function readIos(scope: CapabilityScope, userAgent: string): boolean {
    if (/iPad|iPhone|iPod/i.test(userAgent)) return true;
    const touchPoints = scope.navigator?.maxTouchPoints ?? 0;
    return scope.navigator?.platform === "MacIntel" && touchPoints > 1;
}

export function readCapabilitySnapshot(
    scope: CapabilityScope = defaultScope(),
    pushEnabled = true,
): CapabilitySnapshot {
    const userAgent = typeof scope.navigator?.userAgent === "string" ? scope.navigator.userAgent : "";
    const serviceWorker = scope.navigator?.serviceWorker;
    return {
        bridge: readConsoleHost(scope) !== null,
        secureContext: scope.isSecureContext !== false,
        notification: hasNotification(scope),
        serviceWorker: serviceWorker !== undefined && serviceWorker !== null,
        pushManager: hasPushManager(scope),
        pushEnabled,
        userAgent,
        brave: readBrave(scope, userAgent),
        ios: readIos(scope, userAgent),
        standalone: readStandalone(scope),
    };
}

export function browserHint(snapshot: CapabilitySnapshot): BrowserHint {
    if (snapshot.ios) return snapshot.standalone ? "safari" : "ios-browser";
    if (snapshot.brave || /Brave\//i.test(snapshot.userAgent)) return "brave";
    if (/Firefox\/|Zen\/|Waterfox\/|LibreWolf\//i.test(snapshot.userAgent)) return "firefox";
    if (
        /Safari\//i.test(snapshot.userAgent) &&
        !/Chrome\/|Chromium\/|CriOS|FxiOS|Edg\/|OPR\//i.test(snapshot.userAgent)
    ) {
        return "safari";
    }
    if (/Chrome\/|Chromium\/|Edg\/|OPR\//i.test(snapshot.userAgent)) return "chromium";
    return "unknown";
}

export function capabilityFromSnapshot(snapshot: CapabilitySnapshot): NotificationCapability {
    const hint = browserHint(snapshot);
    if (snapshot.bridge) return { state: "desktop-app", hint };
    if (!snapshot.secureContext) return { state: "insecure", hint };
    if (!snapshot.notification) return { state: "unsupported", hint };
    if (!snapshot.serviceWorker || !snapshot.pushManager || !snapshot.pushEnabled) {
        return { state: "page-only", hint };
    }
    return { state: "push", hint };
}

export function detectCapability(
    pushEnabled = true,
    scope: CapabilityScope = defaultScope(),
): NotificationCapability {
    return capabilityFromSnapshot(readCapabilitySnapshot(scope, pushEnabled));
}
