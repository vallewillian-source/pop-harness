import { request, type RequestOptions } from "./client";

export const SERVICE_WORKER_PATH = "/sw.js";
export const SERVICE_WORKER_SCOPE = "/";

export type PushKeyStatus = {
    enabled: boolean;
    public_key: string | null;
};

export type BrowserPushSubscription = {
    endpoint: string;
    keys: {
        p256dh: string;
        auth: string;
    };
};

export type PushSubscriptionRecord = {
    id: string;
    org_id: string;
    actor_id: string;
    endpoint: string;
    created_at: number;
};

export type PushSubscriptionLookup = {
    registered: boolean;
    id: string | null;
};

export type PushTestReason =
    | "ok"
    | "expired"
    | "rejected"
    | "unreachable"
    | "not_registered";

export type PushTestResult = {
    delivered: boolean;
    status: number | null;
    reason: PushTestReason;
};

export function pushKeyPath(org: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/push/key`;
}

export function pushSubscriptionsPath(org: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/push/subscriptions`;
}

export function pushSubscriptionPath(org: string, id: string): string {
    return `${pushSubscriptionsPath(org)}/${encodeURIComponent(id)}`;
}

export function pushSubscriptionLookupPath(org: string): string {
    return `${pushSubscriptionsPath(org)}/lookup`;
}

export function pushSubscriptionRemovePath(org: string): string {
    return `${pushSubscriptionsPath(org)}/remove`;
}

export function pushTestPath(org: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/push/test`;
}

const PUSH_SUBSCRIPTION_STORAGE_PREFIX = "poph-console.push-subscription";

function pushSubscriptionStorageKey(org: string): string {
    return `${PUSH_SUBSCRIPTION_STORAGE_PREFIX}.${org}`;
}

export function storedPushSubscriptionId(org: string): string | null {
    try {
        const value = globalThis.sessionStorage?.getItem(pushSubscriptionStorageKey(org));
        return value === null || value === undefined || value === "" ? null : value;
    } catch {
        return null;
    }
}

export function storePushSubscriptionId(org: string, id: string): void {
    try {
        globalThis.sessionStorage?.setItem(pushSubscriptionStorageKey(org), id);
    } catch {
        return;
    }
}

export function clearPushSubscriptionId(org: string): void {
    try {
        globalThis.sessionStorage?.removeItem(pushSubscriptionStorageKey(org));
    } catch {
        return;
    }
}

export async function fetchPushKey(org: string): Promise<PushKeyStatus> {
    return request<PushKeyStatus>(pushKeyPath(org));
}

export async function registerPushSubscription(
    org: string,
    subscription: BrowserPushSubscription,
): Promise<PushSubscriptionRecord> {
    return request<PushSubscriptionRecord>(pushSubscriptionsPath(org), {
        method: "POST",
        body: JSON.stringify(subscription),
    });
}

export async function removePushSubscription(org: string, id: string): Promise<void> {
    await request<void>(pushSubscriptionPath(org, id), { method: "DELETE" });
}

export async function lookupPushSubscription(
    org: string,
    endpoint: string,
): Promise<PushSubscriptionLookup> {
    return request<PushSubscriptionLookup>(pushSubscriptionLookupPath(org), {
        method: "POST",
        body: JSON.stringify({ endpoint }),
    });
}

export async function removePushSubscriptionByEndpoint(
    org: string,
    endpoint: string,
    options: RequestOptions = {},
): Promise<void> {
    await request<void>(
        pushSubscriptionRemovePath(org),
        {
            method: "POST",
            body: JSON.stringify({ endpoint }),
        },
        options,
    );
}

export async function sendTestPush(org: string, endpoint: string): Promise<PushTestResult> {
    return request<PushTestResult>(pushTestPath(org), {
        method: "POST",
        body: JSON.stringify({ endpoint }),
    });
}

export function base64UrlToBytes(value: string): Uint8Array<ArrayBuffer> {
    const padding = "=".repeat((4 - (value.length % 4)) % 4);
    const normalized = (value + padding).replace(/-/g, "+").replace(/_/g, "/");
    const raw = atob(normalized);
    const bytes = new Uint8Array(raw.length);
    for (let index = 0; index < raw.length; index += 1) {
        bytes[index] = raw.charCodeAt(index);
    }
    return bytes;
}

function keyBytes(source: ArrayBuffer | ArrayBufferView | null | undefined): Uint8Array | null {
    if (source === null || source === undefined) return null;
    if (source instanceof ArrayBuffer) return new Uint8Array(source);
    if (ArrayBuffer.isView(source)) {
        return new Uint8Array(source.buffer, source.byteOffset, source.byteLength);
    }
    if (Object.prototype.toString.call(source) === "[object ArrayBuffer]") {
        return new Uint8Array(source as ArrayBuffer);
    }
    return null;
}

export function sameApplicationServerKey(
    subscriptionKey: ArrayBuffer | ArrayBufferView | null | undefined,
    serverKey: string,
): boolean {
    const bytes = keyBytes(subscriptionKey);
    if (bytes === null) return false;
    let expected: Uint8Array<ArrayBuffer>;
    try {
        expected = base64UrlToBytes(serverKey.trim());
    } catch {
        return false;
    }
    if (expected.length === 0 || expected.length !== bytes.length) return false;
    let difference = 0;
    for (let index = 0; index < bytes.length; index += 1) {
        difference |= (bytes[index] ?? 0) ^ (expected[index] ?? 0);
    }
    return difference === 0;
}

export function subscriptionMatchesServerKey(
    subscription: Pick<PushSubscription, "options"> | null | undefined,
    serverKey: string,
): boolean {
    if (subscription === null || subscription === undefined) return false;
    return sameApplicationServerKey(subscription.options?.applicationServerKey ?? null, serverKey);
}

export function subscriptionPayload(subscription: PushSubscription): BrowserPushSubscription {
    const json = subscription.toJSON();
    const endpoint = json.endpoint ?? subscription.endpoint;
    const p256dh = json.keys?.["p256dh"];
    const auth = json.keys?.["auth"];
    if (!endpoint || !p256dh || !auth) {
        throw new Error("the browser returned an incomplete push subscription");
    }
    return { endpoint, keys: { p256dh, auth } };
}

export async function registerServiceWorker(
    container: ServiceWorkerContainer | undefined = globalThis.navigator?.serviceWorker,
): Promise<ServiceWorkerRegistration | null> {
    if (!container || typeof container.register !== "function") return null;
    return container.register(SERVICE_WORKER_PATH, { scope: SERVICE_WORKER_SCOPE });
}

export type NotificationPermissionSource = {
    readonly permission: NotificationPermission;
    requestPermission: () => Promise<NotificationPermission>;
};

export type EnablePushOptions = {
    serviceWorker?: ServiceWorkerContainer;
    notification?: NotificationPermissionSource;
    permission?: NotificationPermission;
};

export async function enablePush(
    org: string,
    options: EnablePushOptions = {},
): Promise<PushSubscriptionRecord | null> {
    const key = await fetchPushKey(org);
    if (!key.enabled || key.public_key === null) return null;
    const registration = await registerServiceWorker(options.serviceWorker);
    if (registration === null) return null;
    let permission = options.permission;
    if (permission === undefined) {
        const notifications = options.notification ?? globalThis.Notification;
        if (!notifications) return null;
        permission =
            notifications.permission === "granted"
                ? "granted"
                : await notifications.requestPermission();
    }
    if (permission !== "granted") return null;
    const current = await registration.pushManager.getSubscription();
    const subscription =
        current ??
        (await registration.pushManager.subscribe({
            userVisibleOnly: true,
            applicationServerKey: base64UrlToBytes(key.public_key),
        }));
    return registerPushSubscription(org, subscriptionPayload(subscription));
}

export async function disablePush(
    org: string,
    id: string,
    registration?: ServiceWorkerRegistration | null,
): Promise<void> {
    await removePushSubscription(org, id);
    const active =
        registration ?? (await globalThis.navigator?.serviceWorker?.getRegistration());
    const subscription = await active?.pushManager.getSubscription();
    if (subscription) await subscription.unsubscribe();
}
