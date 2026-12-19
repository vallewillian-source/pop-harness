import { ApiError } from "../api/client";
import {
    base64UrlToBytes,
    fetchPushKey,
    lookupPushSubscription,
    registerPushSubscription,
    removePushSubscriptionByEndpoint,
    sameApplicationServerKey,
    subscriptionPayload,
    type PushKeyStatus,
} from "../api/push";
import { detectCapability, type BrowserHint } from "./capability";
import {
    currentNotificationPermission,
    type NotificationPermissionSource,
} from "./permission";
import { readNotificationPreference } from "./preferences";

export const SERVICE_WORKER_READY_TIMEOUT_MS = 5000;
export const SIGN_OUT_CLEANUP_BUDGET_MS = 2000;

export type RegistrationFailureReason =
    | "push-service-unavailable"
    | "denied"
    | "network"
    | "server-disabled";

export type RegistrationOutcome =
    | { ok: true; endpoint: string; id: string | null; registered: boolean }
    | { ok: false; reason: RegistrationFailureReason; hint?: BrowserHint };

export type ReconcileOutcome =
    | RegistrationOutcome
    | { ok: false; reason: "not-enabled" };

export type RemoveOutcome =
    | { ok: true; removed: boolean }
    | { ok: false; reason: RegistrationFailureReason };

export type RegistrationOptions = {
    serviceWorker?: ServiceWorkerContainer;
    hint?: BrowserHint;
    storage?: Storage | null;
    permission?: NotificationPermission;
    notification?: NotificationPermissionSource | null;
    readyTimeoutMs?: number;
};

function failureHint(hint: BrowserHint): { hint?: BrowserHint } {
    return hint === "brave" ? { hint: "brave" } : {};
}

function pushServiceUnavailable(hint: BrowserHint): RegistrationOutcome {
    return { ok: false, reason: "push-service-unavailable", ...failureHint(hint) };
}

function errorName(error: unknown): string {
    if (error !== null && typeof error === "object" && "name" in error) {
        return String((error as { name?: unknown }).name ?? "");
    }
    return "";
}

function errorMessage(error: unknown): string {
    if (error instanceof Error) return error.message;
    if (error !== null && typeof error === "object" && "message" in error) {
        return String((error as { message?: unknown }).message ?? "");
    }
    return typeof error === "string" ? error : "";
}

export function classifyRegistrationError(
    error: unknown,
    hint: BrowserHint = "unknown",
): { reason: RegistrationFailureReason; hint?: BrowserHint } {
    if (error instanceof ApiError) {
        if (error.status === 503 || error.code === "push_disabled") {
            return { reason: "server-disabled" };
        }
        return { reason: "network" };
    }
    const name = errorName(error);
    const message = errorMessage(error);
    if (name === "NotAllowedError" || name === "SecurityError") {
        return { reason: "denied" };
    }
    if (/\bpermission\b|denied/i.test(message)) {
        return { reason: "denied" };
    }
    if (
        name === "AbortError" ||
        name === "PushServiceError" ||
        /push service|no push service|gcm|fcm|registration failed/i.test(message)
    ) {
        return { reason: "push-service-unavailable", ...failureHint(hint) };
    }
    if (name === "TypeError" || /network|failed to fetch|load failed/i.test(message)) {
        return { reason: "network" };
    }
    return { reason: "push-service-unavailable", ...failureHint(hint) };
}

function containerOf(options: RegistrationOptions): ServiceWorkerContainer | undefined {
    return options.serviceWorker ?? globalThis.navigator?.serviceWorker;
}

export async function existingServiceWorkerRegistration(
    container: ServiceWorkerContainer | null | undefined = globalThis.navigator?.serviceWorker,
): Promise<ServiceWorkerRegistration | null> {
    if (!container || typeof container.getRegistration !== "function") return null;
    try {
        const registration = await container.getRegistration();
        return registration ?? null;
    } catch {
        return null;
    }
}

export async function waitForServiceWorkerRegistration(
    container: ServiceWorkerContainer | null | undefined = globalThis.navigator?.serviceWorker,
    timeoutMs: number = SERVICE_WORKER_READY_TIMEOUT_MS,
): Promise<ServiceWorkerRegistration | null> {
    if (!container) return null;
    const ready = (container as { ready?: Promise<ServiceWorkerRegistration> }).ready;
    if (ready !== undefined && ready !== null && typeof ready.then === "function") {
        let timer: ReturnType<typeof setTimeout> | null = null;
        try {
            const timeout = new Promise<null>((resolve) => {
                timer = setTimeout(() => resolve(null), timeoutMs);
            });
            const registration = await Promise.race([ready, timeout]);
            return registration ?? null;
        } catch {
            return null;
        } finally {
            if (timer !== null) clearTimeout(timer);
        }
    }
    return existingServiceWorkerRegistration(container);
}

export async function currentPushEndpoint(
    container: ServiceWorkerContainer | null | undefined = globalThis.navigator?.serviceWorker,
): Promise<string | null> {
    const registration = await existingServiceWorkerRegistration(container);
    const pushManager = registration?.pushManager;
    if (!pushManager || typeof pushManager.getSubscription !== "function") return null;
    try {
        const subscription = await pushManager.getSubscription();
        return subscription?.endpoint ?? null;
    } catch {
        return null;
    }
}

export async function registerForPush(
    org: string,
    options: RegistrationOptions = {},
): Promise<RegistrationOutcome> {
    const container = containerOf(options);
    const hint = options.hint ?? detectCapability().hint;
    let key: PushKeyStatus;
    try {
        key = await fetchPushKey(org);
    } catch (error) {
        return { ok: false, ...classifyRegistrationError(error, hint) };
    }
    if (!key.enabled || key.public_key === null || key.public_key === "") {
        return { ok: false, reason: "server-disabled" };
    }
    const registration = await waitForServiceWorkerRegistration(container, options.readyTimeoutMs);
    if (registration === null) return pushServiceUnavailable(hint);
    try {
        const pushManager = registration.pushManager;
        if (
            !pushManager ||
            typeof pushManager.getSubscription !== "function" ||
            typeof pushManager.subscribe !== "function"
        ) {
            return pushServiceUnavailable(hint);
        }
        const existing = await pushManager.getSubscription();
        if (existing !== null && existing !== undefined) {
            const matches = sameApplicationServerKey(
                existing.options?.applicationServerKey ?? null,
                key.public_key,
            );
            if (matches) {
                const found = await lookupPushSubscription(org, existing.endpoint);
                if (found.registered) {
                    return {
                        ok: true,
                        endpoint: existing.endpoint,
                        id: found.id,
                        registered: true,
                    };
                }
                const saved = await registerPushSubscription(org, subscriptionPayload(existing));
                const confirmed = await lookupPushSubscription(org, existing.endpoint);
                return {
                    ok: true,
                    endpoint: existing.endpoint,
                    id: confirmed.id ?? found.id ?? saved.id,
                    registered: confirmed.registered,
                };
            }
            await Promise.resolve()
                .then(() => existing.unsubscribe())
                .catch(() => undefined);
        }
        const subscription = await pushManager.subscribe({
            userVisibleOnly: true,
            applicationServerKey: base64UrlToBytes(key.public_key),
        });
        const saved = await registerPushSubscription(org, subscriptionPayload(subscription));
        const confirmed = await lookupPushSubscription(org, subscription.endpoint);
        return {
            ok: true,
            endpoint: subscription.endpoint,
            id: confirmed.id ?? saved.id,
            registered: confirmed.registered,
        };
    } catch (error) {
        return { ok: false, ...classifyRegistrationError(error, hint) };
    }
}

export async function reconcilePushRegistration(
    org: string,
    options: RegistrationOptions = {},
): Promise<ReconcileOutcome> {
    const permission = options.permission ?? currentNotificationPermission(options.notification);
    const preference = readNotificationPreference(org, options.storage);
    if (permission !== "granted" || preference !== "on") {
        return { ok: false, reason: "not-enabled" };
    }
    return registerForPush(org, options);
}

export async function removePushRegistration(
    org: string,
    options: RegistrationOptions = {},
): Promise<RemoveOutcome> {
    const hint = options.hint ?? detectCapability().hint;
    const endpoint = await currentPushEndpoint(containerOf(options));
    if (endpoint === null) return { ok: true, removed: false };
    try {
        await removePushSubscriptionByEndpoint(org, endpoint);
        return { ok: true, removed: true };
    } catch (error) {
        const classified = classifyRegistrationError(error, hint);
        return { ok: false, reason: classified.reason };
    }
}

export function removePushSubscriptionForSignOut(
    org: string | null | undefined,
    options: { serviceWorker?: ServiceWorkerContainer; budgetMs?: number } = {},
): Promise<boolean> {
    if (typeof org !== "string" || org === "") return Promise.resolve(false);
    const budget = options.budgetMs ?? SIGN_OUT_CLEANUP_BUDGET_MS;
    const container = options.serviceWorker ?? globalThis.navigator?.serviceWorker;
    return new Promise<boolean>((resolve) => {
        let settled = false;
        let timer: ReturnType<typeof setTimeout> | null = null;
        const finish = (value: boolean) => {
            if (settled) return;
            settled = true;
            if (timer !== null) clearTimeout(timer);
            resolve(value);
        };
        timer = setTimeout(() => finish(false), budget);
        void (async () => {
            try {
                const endpoint = await currentPushEndpoint(container);
                if (settled) return;
                if (endpoint === null) {
                    finish(false);
                    return;
                }
                await removePushSubscriptionByEndpoint(org, endpoint, { closeSession: false });
                finish(true);
            } catch {
                finish(false);
            }
        })();
    });
}
