const DEFAULT_URL = "/";
const DEFAULT_TITLE = "POP Console";
const DEFAULT_ICON = "/icons/icon-192.png";
const TEMPLATE_CACHE = "poph-console-notifications-v1";
const TEMPLATE_KEY = "/notification-templates";
const MAX_TEMPLATE_LENGTH = 200;
const TEMPLATE_KEYS = [
    "pushTitleMessage",
    "pushBodyMessage",
    "pushTitleAssigned",
    "pushBodyAssigned",
];
const KIND_TEMPLATES = {
    "message.created": { title: "pushTitleMessage", body: "pushBodyMessage" },
    "assignment.changed": { title: "pushTitleAssigned", body: "pushBodyAssigned" },
};
const LOCALE_PATTERN = /^[A-Za-z]{2,8}(?:-[A-Za-z0-9]{1,8})*$/;

function resolveSameOriginUrl(value) {
    if (typeof value !== "string" || value.length === 0 || value !== value.trim()) return null;
    if (value.startsWith("/")) {
        if (value.startsWith("//")) return null;
        try {
            const parsed = new URL(value, self.location.origin);
            if (parsed.origin !== self.location.origin) return null;
            return parsed.href;
        } catch {
            return null;
        }
    }
    try {
        const parsed = new URL(value);
        if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return null;
        if (parsed.origin !== self.location.origin) return null;
        return parsed.href;
    } catch {
        return null;
    }
}

function sameOriginUrl(value) {
    return resolveSameOriginUrl(value) !== null;
}

function targetUrl(data) {
    const value = data && typeof data.url === "string" ? data.url : "";
    return resolveSameOriginUrl(value) ?? self.location.origin + DEFAULT_URL;
}

function validateStrings(strings) {
    if (!strings || typeof strings !== "object" || Array.isArray(strings)) return null;
    const keys = Object.keys(strings);
    if (keys.length === 0) return null;
    const clean = {};
    for (const key of keys) {
        if (!TEMPLATE_KEYS.includes(key)) return null;
        const value = strings[key];
        if (typeof value !== "string" || value.length === 0 || value.length > MAX_TEMPLATE_LENGTH) {
            return null;
        }
        clean[key] = value;
    }
    return clean;
}

function templateRecordFromMessage(data) {
    if (!data || typeof data !== "object" || data.type !== "notification-templates") return null;
    if (data.version !== 1) return null;
    if (typeof data.locale !== "string" || !LOCALE_PATTERN.test(data.locale)) return null;
    const strings = validateStrings(data.strings);
    if (strings === null) return null;
    return { version: 1, locale: data.locale, strings };
}

function storedTemplateRecord(record) {
    if (!record || typeof record !== "object" || record.version !== 1) return null;
    const strings = validateStrings(record.strings);
    if (strings === null) return null;
    const locale = typeof record.locale === "string" ? record.locale : "";
    return { version: 1, locale, strings };
}

function isTrustedWindowSender(event) {
    if (!event || event.origin !== self.location.origin) return false;
    const source = event.source;
    if (!source || typeof source !== "object") return false;
    if (source.type !== "window") return false;
    return sameOriginUrl(source.url);
}

async function readTemplates() {
    try {
        const cache = await self.caches.open(TEMPLATE_CACHE);
        const response = await cache.match(TEMPLATE_KEY);
        if (!response) return null;
        const record = await response.json();
        return storedTemplateRecord(record);
    } catch {
        return null;
    }
}

async function storeTemplates(record) {
    const cache = await self.caches.open(TEMPLATE_CACHE);
    const response = new Response(JSON.stringify(record), {
        headers: { "Content-Type": "application/json" },
    });
    await cache.put(TEMPLATE_KEY, response);
}

function parsePayload(event) {
    if (!event.data) return {};
    try {
        const parsed = event.data.json();
        return parsed && typeof parsed === "object" ? parsed : {};
    } catch {
        return {};
    }
}

function substitute(template, payload) {
    const department = typeof payload.department === "string" ? payload.department : "";
    const channel = typeof payload.channel === "string" ? payload.channel : "";
    return template
        .replace(/\{department\}/g, () => department)
        .replace(/\{channel\}/g, () => channel);
}

function localizedText(payload, templates) {
    const fallbackTitle =
        typeof payload.title === "string" && payload.title.length > 0 ? payload.title : DEFAULT_TITLE;
    const fallbackBody = typeof payload.body === "string" ? payload.body : "";
    const keys =
        typeof payload.kind === "string" &&
        Object.prototype.hasOwnProperty.call(KIND_TEMPLATES, payload.kind)
            ? KIND_TEMPLATES[payload.kind]
            : null;
    if (!keys || !templates) return { title: fallbackTitle, body: fallbackBody };
    const strings = templates.strings;
    const titleTemplate = typeof strings[keys.title] === "string" ? strings[keys.title] : null;
    const bodyTemplate = typeof strings[keys.body] === "string" ? strings[keys.body] : null;
    return {
        title: titleTemplate === null ? fallbackTitle : substitute(titleTemplate, payload),
        body: bodyTemplate === null ? fallbackBody : substitute(bodyTemplate, payload),
    };
}

function notificationTag(payload) {
    if (typeof payload.tag === "string" && payload.tag.length > 0) return payload.tag;
    if (typeof payload.conversation_id === "string" && payload.conversation_id.length > 0) {
        return `conversation:${payload.conversation_id}`;
    }
    return undefined;
}

let notificationSequence = 0;

function nextNotificationMarker() {
    notificationSequence += 1;
    return `${Date.now()}:${notificationSequence}:${Math.random().toString(36).slice(2)}`;
}

function notificationOptions(payload, body) {
    const tag = notificationTag(payload);
    const options = {
        body,
        icon: DEFAULT_ICON,
        badge: DEFAULT_ICON,
        data: { url: targetUrl(payload), marker: nextNotificationMarker() },
    };
    if (tag !== undefined) {
        options.tag = tag;
        options.renotify = typeof payload.renotify === "boolean" ? payload.renotify : true;
    }
    return options;
}

function hasFocusedVisibleWindow() {
    return self.clients
        .matchAll({ type: "window", includeUncontrolled: true })
        .then((windows) =>
            windows.some(
                (client) =>
                    sameOriginUrl(client.url) &&
                    client.focused === true &&
                    client.visibilityState === "visible",
            ),
        )
        .catch(() => false);
}

async function closeSuppressed(registration, options) {
    if (!registration || typeof registration.getNotifications !== "function") return;
    try {
        const marker = options.data && options.data.marker;
        if (typeof marker !== "string" || marker.length === 0) return;
        const shown = await registration.getNotifications();
        for (const notification of shown) {
            if (!notification || typeof notification.close !== "function") continue;
            const data = notification.data;
            if (data && data.marker === marker) notification.close();
        }
    } catch {
        return;
    }
}

self.addEventListener("install", () => {
    self.skipWaiting();
});

self.addEventListener("activate", (event) => {
    event.waitUntil(self.clients.claim());
});

self.addEventListener("push", (event) => {
    event.waitUntil(
        (async () => {
            const payload = parsePayload(event);
            const templates = await readTemplates();
            const { title, body } = localizedText(payload, templates);
            const options = notificationOptions(payload, body);
            const isTest = payload.kind === "test";
            const suppressed = isTest ? false : await hasFocusedVisibleWindow();
            await self.registration.showNotification(title, options);
            if (suppressed) await closeSuppressed(self.registration, options);        })(),
    );
});

self.addEventListener("notificationclick", (event) => {
    event.notification.close();
    const target = targetUrl(event.notification.data);
    event.waitUntil(
        (async () => {
            const windows = await self.clients.matchAll({
                type: "window",
                includeUncontrolled: true,
            });
            const sameOrigin = windows.filter((client) => sameOriginUrl(client.url));
            const preferred = sameOrigin.find((client) => client.url === target) ?? sameOrigin[0];
            if (preferred) {
                if (typeof preferred.focus === "function") {
                    try {
                        await preferred.focus();
                    } catch {}
                }
                if (typeof preferred.postMessage === "function") {
                    preferred.postMessage({ type: "notification-click", url: target });
                }
                return undefined;
            }
            return self.clients.openWindow(target);
        })(),
    );
});

self.addEventListener("pushsubscriptionchange", (event) => {
    const oldSubscription = event.oldSubscription;
    const oldOptions = oldSubscription && oldSubscription.options ? oldSubscription.options : null;
    const oldKey = oldOptions ? oldOptions.applicationServerKey : undefined;
    event.waitUntil(
        (async () => {
            try {
                const pushManager = self.registration && self.registration.pushManager;
                if (pushManager && typeof pushManager.subscribe === "function") {
                    const options = { userVisibleOnly: true };
                    if (oldKey !== undefined && oldKey !== null) {
                        options.applicationServerKey = oldKey;
                    }
                    await pushManager.subscribe(options);
                }
            } catch {}
            try {
                const windows = await self.clients.matchAll({
                    type: "window",
                    includeUncontrolled: true,
                });
                for (const client of windows) {
                    if (sameOriginUrl(client.url) && typeof client.postMessage === "function") {
                        client.postMessage({ type: "subscription-changed" });
                    }
                }
            } catch {}
        })(),
    );
});

self.addEventListener("message", (event) => {
    if (!isTrustedWindowSender(event)) return;
    const record = templateRecordFromMessage(event.data);
    if (record === null) return;
    event.waitUntil(storeTemplates(record));
});
