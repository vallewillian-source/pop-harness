export const NOTIFICATION_TEMPLATE_CACHE = "poph-console-notifications-v1";

export const NOTIFICATION_TEMPLATE_KEYS = [
    "pushTitleMessage",
    "pushBodyMessage",
    "pushTitleAssigned",
    "pushBodyAssigned",
] as const;

export type NotificationTemplateKey = (typeof NOTIFICATION_TEMPLATE_KEYS)[number];

export type NotificationTemplateStrings = Record<NotificationTemplateKey, string>;

export type NotificationTemplatesPayload = {
    locale: string;
    strings: NotificationTemplateStrings;
};

export type NotificationTemplatesMessage = {
    type: "notification-templates";
    version: 1;
    locale: string;
    strings: NotificationTemplateStrings;
};

export type NotificationClickMessage = {
    type: "notification-click";
    url: string;
};

export type SubscriptionChangedMessage = {
    type: "subscription-changed";
};

export type ServiceWorkerMessageSource = {
    addEventListener: (type: "message", listener: (event: MessageEvent) => void) => void;
    removeEventListener: (type: "message", listener: (event: MessageEvent) => void) => void;
};

export async function postNotificationTemplates(
    templates: NotificationTemplatesPayload,
    container: ServiceWorkerContainer | null | undefined = globalThis.navigator?.serviceWorker,
): Promise<boolean> {
    if (!container || typeof container.ready?.then !== "function") return false;
    try {
        const registration = await container.ready;
        const worker = registration?.active;
        if (!worker || typeof worker.postMessage !== "function") return false;
        const message: NotificationTemplatesMessage = {
            type: "notification-templates",
            version: 1,
            locale: templates.locale,
            strings: templates.strings,
        };
        worker.postMessage(message);
        return true;
    } catch {
        return false;
    }
}

function safeNotificationUrl(value: string): string | null {
    if (value.length === 0 || value !== value.trim()) return null;
    const origin = globalThis.location?.origin;
    const hasOrigin = typeof origin === "string" && origin.length > 0 && origin !== "null";
    if (value.startsWith("/")) {
        if (value.startsWith("//")) return null;
        if (!hasOrigin) return value;
        try {
            const parsed = new URL(value, origin);
            if (parsed.origin !== origin) return null;
            return parsed.href;
        } catch {
            return null;
        }
    }
    if (!hasOrigin) return null;
    try {
        const parsed = new URL(value);
        if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return null;
        if (parsed.origin !== origin) return null;
        return parsed.href;
    } catch {
        return null;
    }
}

export function onNotificationClick(
    handler: (url: string) => void,
    source: ServiceWorkerMessageSource | null | undefined = globalThis.navigator?.serviceWorker,
): () => void {
    if (!source || typeof source.addEventListener !== "function") return () => {};
    const listener = (event: MessageEvent) => {
        const data = event?.data;
        if (!data || typeof data !== "object") return;
        if ((data as { type?: unknown }).type !== "notification-click") return;
        const raw = (data as { url?: unknown }).url;
        if (typeof raw !== "string" || raw.length === 0) return;
        const url = safeNotificationUrl(raw);
        if (url === null) return;
        handler(url);
    };
    source.addEventListener("message", listener);
    return () => source.removeEventListener("message", listener);
}

export function onSubscriptionChanged(
    handler: () => void,
    source: ServiceWorkerMessageSource | null | undefined = globalThis.navigator?.serviceWorker,
): () => void {
    if (!source || typeof source.addEventListener !== "function") return () => {};
    const listener = (event: MessageEvent) => {
        const data = event?.data;
        if (!data || typeof data !== "object") return;
        if ((data as { type?: unknown }).type !== "subscription-changed") return;
        handler();
    };
    source.addEventListener("message", listener);
    return () => source.removeEventListener("message", listener);
}
