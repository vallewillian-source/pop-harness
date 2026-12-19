import { readConsoleHost, type ConsoleHostBridge } from "./capability";

export const DEFAULT_NOTIFICATION_ICON = "/icons/icon-192.png";
export const NOTIFICATION_TAG_PREFIX = "conversation:";
export const DEFAULT_NOTIFICATION_TAG = "poph-console";

export type PresenterChannel = "bridge" | "service-worker" | "constructor" | "none";

export type ConsoleNotification = {
    title: string;
    body: string;
    conversationId?: string | null;
    tag?: string | null;
    url?: string | null;
    silent?: boolean;
};

export type PresenterEnvironment = {
    bridge?: ConsoleHostBridge | null;
    registration?: Pick<ServiceWorkerRegistration, "showNotification"> | null;
    notifications?: typeof Notification | null;
    focusWindow?: () => void;
    navigate?: (url: string) => void;
};

export type PresenterResult = {
    channel: PresenterChannel;
    delivered: boolean;
};

function resolveBridge(environment: PresenterEnvironment): ConsoleHostBridge | null {
    if (environment.bridge !== undefined) return environment.bridge;
    return readConsoleHost();
}

function resolveNotifications(environment: PresenterEnvironment): typeof Notification | null {
    if (environment.notifications !== undefined) return environment.notifications;
    const notifications = globalThis.Notification;
    return notifications === undefined || notifications === null ? null : notifications;
}

function attempt(action: () => void): void {
    try {
        action();
    } catch {
        return;
    }
}

function defaultFocusWindow(): void {
    const scope = globalThis as unknown as { focus?: () => void };
    attempt(() => scope.focus?.());
}

function defaultNavigate(url: string): void {
    attempt(() => globalThis.location?.assign(url));
}

export function presenterChoice(environment: PresenterEnvironment = {}): PresenterChannel {
    if (resolveBridge(environment) !== null) return "bridge";
    if (
        environment.registration !== undefined &&
        environment.registration !== null &&
        typeof environment.registration.showNotification === "function"
    ) {
        return "service-worker";
    }
    if (resolveNotifications(environment) !== null) return "constructor";
    return "none";
}

export function notificationTag(
    conversationId?: string | null,
    fallback?: string | null,
): string {
    const raw =
        typeof conversationId === "string" && conversationId.trim() !== ""
            ? `${NOTIFICATION_TAG_PREFIX}${conversationId.trim()}`
            : typeof fallback === "string" && fallback.trim() !== ""
              ? fallback.trim()
              : DEFAULT_NOTIFICATION_TAG;
    const cleaned = raw.replace(/[^A-Za-z0-9:_-]/g, "-").slice(0, 64);
    return cleaned === "" ? DEFAULT_NOTIFICATION_TAG : cleaned;
}

export function notificationPath(url?: string | null): string {
    if (typeof url !== "string" || url === "") return "/";
    if (url.startsWith("/") && !url.startsWith("//")) return url;
    try {
        const origin = globalThis.location?.origin ?? "http://localhost";
        const parsed = new URL(url, origin);
        if (parsed.origin !== origin) return "/";
        const path = `${parsed.pathname}${parsed.search}${parsed.hash}`;
        return path.startsWith("/") && !path.startsWith("//") ? path : "/";
    } catch {
        return "/";
    }
}

export async function presentNotification(
    notification: ConsoleNotification,
    environment: PresenterEnvironment = {},
): Promise<PresenterResult> {
    const channel = presenterChoice(environment);
    const tag = notificationTag(notification.conversationId, notification.tag);
    const url = notificationPath(notification.url);
    const silent = notification.silent === true;
    const body = typeof notification.body === "string" ? notification.body : "";

    if (channel === "bridge") {
        const bridge = resolveBridge(environment);
        if (bridge === null) return { channel: "none", delivered: false };
        try {
            const delivered = await bridge.notify({
                title: notification.title,
                body,
                tag,
                url,
                silent,
            });
            return { channel: "bridge", delivered: delivered === true };
        } catch {
            return { channel: "bridge", delivered: false };
        }
    }

    if (channel === "service-worker") {
        const registration = environment.registration;
        if (
            registration === undefined ||
            registration === null ||
            typeof registration.showNotification !== "function"
        ) {
            return { channel: "none", delivered: false };
        }
        try {
            await registration.showNotification(notification.title, {
                body,
                tag,
                silent,
                icon: DEFAULT_NOTIFICATION_ICON,
                badge: DEFAULT_NOTIFICATION_ICON,
                data: { url },
            });
            return { channel: "service-worker", delivered: true };
        } catch {
            return { channel: "service-worker", delivered: false };
        }
    }

    if (channel === "constructor") {
        const Notifications = resolveNotifications(environment);
        if (Notifications === null) return { channel: "none", delivered: false };
        try {
            const shown = new Notifications(notification.title, {
                body,
                tag,
                silent,
                icon: DEFAULT_NOTIFICATION_ICON,
                badge: DEFAULT_NOTIFICATION_ICON,
                data: { url },
            });
            shown.onclick = () => {
                const focus = environment.focusWindow ?? defaultFocusWindow;
                const navigate = environment.navigate ?? defaultNavigate;
                attempt(() => focus());
                attempt(() => navigate(url));
                attempt(() => shown.close());
            };
            return { channel: "constructor", delivered: true };
        } catch {
            return { channel: "constructor", delivered: false };
        }
    }

    return { channel: "none", delivered: false };
}
